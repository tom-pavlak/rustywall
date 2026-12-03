#!/usr/bin/env bash
set -euo pipefail

# The release workflow fills this in for versioned installers.
default_release_url=''

fail() {
    printf 'RustyWall: %s\n' "$*" >&2
    exit 1
}

usage() {
    cat <<'EOF'
Usage: bash install.sh [--binary PATH | --release-url HTTPS_URL | --uninstall]

Manage RustyWall on 64-bit Raspberry Pi OS Desktop. Run as the desktop user.
The installer uses sudo to manage systemd and desktop auto-login.

  --binary PATH           Install a local ARM64 Linux binary.
  --release-url HTTPS_URL Download the binary and checksum from this directory.
  --uninstall             Remove the app and kiosk setup, keeping calendar data.
  --help                  Show this help.
EOF
}

lightdm_autologin() {
    printf '[Seat:*]\nautologin-user=%s\nautologin-user-timeout=0\n' "$desktop_user"
}

managed_service() {
    [[ -f "$1" && ! -L "$1" ]] &&
        grep -Fxq -- "# Installed by RustyWall install.sh" "$1" &&
        grep -Fxq -- "User=$desktop_user" "$1"
}

managed_lightdm() {
    managed_service "$unit" &&
        [[ -f "$lightdm_config" && ! -L "$lightdm_config" ]] &&
        cmp -s -- "$lightdm_config" <(lightdm_autologin)
}

remove_kiosk_autostart() {
    if [[ ! -f "$autostart" ]] || ! grep -Fxq -- "$kiosk_line" "$autostart"; then
        return
    fi

    local path staged
    path=$(readlink -f -- "$autostart")
    staged=$(mktemp -- "${path}.rustywall.XXXXXX")
    if ! cp -p -- "$path" "$staged" ||
        ! awk -v entry="$kiosk_line" '$0 != entry' "$path" > "$staged" ||
        ! mv -fT -- "$staged" "$path"; then
        rm -f -- "$staged"
        fail "Could not remove the kiosk entry from $autostart."
    fi
}

uninstall_rustywall() {
    local remove_lightdm=false restart_desktop=false
    local target_file="$install_dir/previous-default-target" target
    if managed_lightdm; then
        remove_lightdm=true
    fi
    if [[ -f "$unit" || "$remove_lightdm" == true || -f "$target_file" ]]; then
        sudo -v
    fi

    remove_kiosk_autostart
    if [[ -L "$kiosk_unit" && $(readlink -- "$kiosk_unit") == "$install_dir/$kiosk_service" ]]; then
        if systemctl --user show-environment >/dev/null 2>&1; then
            if [[ -f "$install_dir/$kiosk_service" ]] ||
                systemctl --user is-active --quiet "$kiosk_service"; then
                systemctl --user stop "$kiosk_service"
            fi
            rm -- "$kiosk_unit"
            systemctl --user daemon-reload
        else
            rm -- "$kiosk_unit"
            restart_desktop=true
        fi
    fi
    if [[ "$remove_lightdm" == true ]]; then
        sudo rm -- "$lightdm_config"
    elif [[ -e "$lightdm_config" || -L "$lightdm_config" ]]; then
        printf 'Kept the existing LightDM configuration at %s.\n' "$lightdm_config"
    fi
    if [[ -f "$unit" ]]; then
        sudo systemctl disable --now "$app_service"
        sudo rm -- "$unit"
        sudo systemctl daemon-reload
    fi
    if [[ -f "$target_file" ]]; then
        target=$(<"$target_file")
        if [[ "$target" =~ ^[a-zA-Z0-9_.@-]+\.target$ && $(systemctl get-default) == graphical.target ]]; then
            sudo systemctl set-default "$target"
        fi
        rm -- "$target_file"
    fi

    rm -f -- "$install_dir/rustywall" "$install_dir/$kiosk_launcher" "$install_dir/$kiosk_service"
    printf 'RustyWall is uninstalled. Calendar data stays in %s.\n' "$data_dir"
    if [[ "$restart_desktop" == true ]]; then
        printf 'Restart the desktop or reboot to close the kiosk if it is still open.\n'
    fi
}

write_units() {
    cat > "$work/$app_service" <<EOF
# Installed by RustyWall install.sh
[Unit]
Description=RustyWall calendar
After=network.target

[Service]
User=$desktop_user
WorkingDirectory=~
ExecStart=/bin/sh -c 'cd .local/share/rustywall/data && exec ../rustywall'
Restart=on-failure
RestartSec=3s
UMask=0077
NoNewPrivileges=yes

[Install]
WantedBy=multi-user.target
EOF

    cat > "$work/$kiosk_service" <<EOF
[Unit]
Description=RustyWall Chromium kiosk

[Service]
ExecStart="%h/.local/share/rustywall/$kiosk_launcher"
Restart=on-failure
RestartSec=3s
EOF

    cat > "$work/$kiosk_launcher" <<'EOF'
#!/bin/sh
set -eu

case "${WAYLAND_DISPLAY:-}" in
    '') exit 0 ;;
    /*) socket=$WAYLAND_DISPLAY ;;
    *) socket=$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY ;;
esac

# A user session can remain active over SSH after the local desktop exits.
url=http://127.0.0.1:3030/
profile=${0%/*}/chromium

run_chromium() {
    umask 077
    # On some Pi boots Chromium stalls when the URL is its startup tab.
    # Open the calendar through the running kiosk once its profile socket is ready.
    chromium --ozone-platform=wayland --kiosk --no-first-run \
        --password-store=basic --no-default-browser-check --hide-crash-restore-bubble \
        --user-data-dir="$profile" about:blank &
    browser=$!

    attempts=0
    while [ "$attempts" -lt 30 ] && kill -0 "$browser" 2>/dev/null; do
        if [ -S "$profile/SingletonSocket" ]; then
            case "$(readlink "$profile/SingletonLock" 2>/dev/null || true)" in
                *-"$browser")
                    if timeout -k 2s 20s chromium --ozone-platform=wayland \
                        --user-data-dir="$profile" "$url"; then
                        wait "$browser"
                        return
                    fi
                    break
                    ;;
            esac
        fi
        sleep 1
        attempts=$((attempts + 1))
    done

    printf 'RustyWall: Chromium could not open the calendar.\n' >&2
    kill "$browser" 2>/dev/null || true
    return 1
}

while [ -S "$socket" ]; do
    if curl --noproxy '*' -fs --max-time 2 -o /dev/null "$url"; then
        run_chromium
        exit
    fi
    sleep 2
done
EOF
}

wait_for_calendar() {
    for (( attempt=0; attempt<15; attempt++ )); do
        if curl --noproxy '*' -fs --max-time 2 -o /dev/null http://127.0.0.1:3030/; then
            return 0
        fi
        sleep 1
    done
    return 1
}

install_binary() {
    install -m 0755 -- "$1" "$work/staged-binary" &&
        mv -fT -- "$work/staged-binary" "$install_dir/rustywall"
}

remember_install_file() {
    local name=$1 path=$2
    shift 2
    if [[ -f "$path" || -L "$path" ]]; then
        "$@" cp -a -- "$path" "$work/$name"
    elif [[ -e "$path" ]]; then
        fail "Cannot replace $path because it is not a file."
    fi
    rollback_names+=("$name")
    rollback_paths+=("$path")
    rollback_privilege+=("${1:-}")
}

restore_install_file() {
    local name=$1 path=$2
    shift 2
    if [[ -e "$work/$name" || -L "$work/$name" ]]; then
        "$@" cp -aT --remove-destination -- "$work/$name" "$path"
    else
        "$@" rm -f -- "$path"
    fi
}

rollback_install() {
    local failed=false app_stopped=true index privilege
    if [[ "$kiosk_reloaded" == true ]] &&
        { [[ "$kiosk_was_active" == true ]] || systemctl --user is-active --quiet "$kiosk_service"; }; then
        systemctl --user stop "$kiosk_service" || failed=true
    fi
    if [[ "$app_restarted" == true ]] && ! sudo systemctl stop "$app_service"; then
        app_stopped=false
        failed=true
    fi
    for (( index=${#rollback_paths[@]} - 1; index>=0; index-- )); do
        privilege=${rollback_privilege[index]}
        if ! restore_install_file "${rollback_names[index]}" "${rollback_paths[index]}" ${privilege:+"$privilege"}; then
            printf 'Could not restore %s.\n' "${rollback_paths[index]}" >&2
            failed=true
        fi
    done
    if [[ "$created_data" == true && "$app_stopped" == true ]]; then
        rmdir -- "$data_dir" 2>/dev/null || true
    fi
    sudo systemctl daemon-reload || failed=true
    if [[ "$app_was_active" == true ]]; then
        sudo systemctl start "$app_service" || failed=true
    fi
    if [[ "$kiosk_reloaded" == true ]]; then
        systemctl --user daemon-reload || failed=true
        if [[ "$kiosk_was_active" == true ]]; then
            systemctl --user start "$kiosk_service" || failed=true
        fi
    fi
    [[ "$failed" == false ]]
}

finish_install() {
    local status=$1
    trap - EXIT
    trap '' HUP INT TERM
    if (( status != 0 )) && [[ "$rollback_pending" == true ]]; then
        printf 'RustyWall: setup failed. Restoring the previous installation state.\n' >&2
        if ! rollback_install; then
            printf 'RustyWall: rollback was incomplete. Recovery files are in %s.\n' "$work" >&2
            exit "$status"
        fi
    fi
    rm -rf -- "$work"
    exit "$status"
}

install_kiosk_autostart() {
    if [[ "$startup_source" == "$autostart" ]] && grep -Fqx -- "$kiosk_line" "$autostart" 2>/dev/null; then
        return
    fi
    local path=$autostart
    if [[ -L "$autostart" ]]; then
        path=$(readlink -f -- "$autostart")
    fi
    remember_install_file previous.autostart "$path"
    mkdir -p -- "${autostart%/*}"
    if [[ "$startup_source" != "$autostart" ]]; then
        cp -- "$startup_source" "$autostart"
    fi
    if grep -Fqx -- "$kiosk_line" "$autostart" 2>/dev/null; then
        return
    fi
    if [[ -f "$autostart" && ! -e "$install_dir/autostart.backup" && ! -L "$install_dir/autostart.backup" ]]; then
        remember_install_file previous.autostart-backup "$install_dir/autostart.backup"
        cp -p -- "$autostart" "$install_dir/autostart.backup"
    fi
    printf '\n%s\n' "$kiosk_line" >> "$autostart"
}

main() {
    local binary='' release_url='' uninstall=false
    while (( $# )); do
        case "$1" in
            --help|-h) usage; return ;;
            --uninstall) uninstall=true; shift ;;
            --binary|--release-url)
                (( $# >= 2 )) && [[ -n "$2" && "$2" != --* ]] || fail "Supply a value for $1."
                [[ -z "$binary" && -z "$release_url" ]] || fail 'Choose one binary source.'
                if [[ "$1" == --binary ]]; then binary=$2; else release_url=$2; fi
                shift 2 ;;
            *) fail "Unknown argument $1. See --help." ;;
        esac
    done

    (( EUID != 0 )) || fail 'Run as the regular Pi desktop user. The installer calls sudo as needed.'
    [[ $(uname -s) == Linux ]] ||
        fail 'Use 64-bit Raspberry Pi OS Desktop on ARM64.'
    command -v flock >/dev/null || fail 'Missing flock. Use Raspberry Pi OS Desktop.'
    if [[ "$uninstall" == true && ( -n "$binary" || -n "$release_url" ) ]]; then
        fail 'Run --uninstall by itself.'
    fi
    if [[ "$uninstall" == false ]]; then
        [[ $(dpkg --print-architecture 2>/dev/null) == arm64 ]] ||
            fail 'Use 64-bit Raspberry Pi OS Desktop on ARM64.'
        for command in labwc chromium curl file raspi-config; do
            command -v "$command" >/dev/null || fail "Missing $command. Use Raspberry Pi OS Desktop with labwc and Chromium."
        done
        [[ -x /usr/sbin/lightdm ]] || fail 'Raspberry Pi OS Desktop with LightDM is required.'
    fi

    # The exit trap needs these paths even when a failed command has unwound main.
    local asset stage target
    desktop_user=$(id -un)
    home=$(getent passwd "$desktop_user" | cut -d: -f6)
    [[ "$home" == /* && -d "$home" ]] || fail 'Could not find your desktop home directory.'
    install_dir="$home/.local/share/rustywall"
    data_dir="$install_dir/data"
    autostart="$home/.config/labwc/autostart"
    app_service="rustywall.service"
    kiosk_launcher="rustywall-kiosk"
    kiosk_service="$kiosk_launcher.service"
    unit="/etc/systemd/system/$app_service"
    lightdm_config="/etc/lightdm/lightdm.conf.d/90-rustywall.conf"
    kiosk_unit="$home/.config/systemd/user/$kiosk_service"
    kiosk_line="(systemctl --user import-environment WAYLAND_DISPLAY && systemctl --user start $kiosk_service) & # RustyWall kiosk"

    umask 077
    mkdir -p -- "$install_dir"
    exec 9>"$install_dir/.install.lock"
    flock -n 9 || fail 'Another RustyWall install or uninstall is already running for this user.'

    if [[ -e "$unit" || -L "$unit" ]] && ! managed_service "$unit"; then
        fail "Existing $unit belongs to another install. Run as the original desktop user or move the custom unit."
    fi
    if [[ "$uninstall" == true ]]; then
        uninstall_rustywall
        return
    fi

    if [[ -e "$lightdm_config" || -L "$lightdm_config" ]] && ! managed_lightdm; then
        fail "Existing $lightdm_config is unmanaged or modified. Move it before installing."
    fi

    startup_source=$autostart
    if [[ ! -e "$autostart" ]]; then
        for stage in /etc/xdg/labwc/autostart /usr/share/labwc/autostart; do
            if [[ -f "$stage" ]]; then
                startup_source=$stage
                break
            fi
        done
    elif [[ ! -f "$autostart" || ! -w "$autostart" ]]; then
        fail "Cannot update $autostart as $desktop_user."
    fi

    if [[ -e "$kiosk_unit" || -L "$kiosk_unit" ]] &&
        [[ $(readlink -- "$kiosk_unit") != "$install_dir/$kiosk_service" ]]; then
        fail "Existing $kiosk_unit belongs to another install. Move the custom unit before installing."
    fi
    app_was_active=false
    if systemctl is-active --quiet "$app_service"; then
        app_was_active=true
    elif [[ -n $(ss -H -ltn 'sport = :3030') ]]; then
        fail 'Port 3030 is already in use. Stop the old local server before installing.'
    fi

    # The main LightDM configuration takes precedence over drop-ins.
    if [[ -r /etc/lightdm/lightdm.conf ]] &&
        awk -v user="$desktop_user" '
            /^[[:space:]]*autologin-user[[:space:]]*=/ {
                sub(/^[^=]*=[[:space:]]*/, ""); sub(/[[:space:]]*$/, "");
                if ($0 != user) conflict = 1
            }
            END { exit !conflict }
        ' /etc/lightdm/lightdm.conf; then
        fail "LightDM already overrides autologin-user in /etc/lightdm/lightdm.conf. Use the intended desktop user there before installing."
    fi

    work=$(mktemp -d "$install_dir/.install.XXXXXX")
    rollback_pending=false app_restarted=false created_data=false
    kiosk_reloaded=false kiosk_was_active=false
    rollback_names=() rollback_paths=() rollback_privilege=()
    trap 'finish_install "$?"' EXIT
    trap 'exit 129' HUP
    trap 'exit 130' INT
    trap 'exit 143' TERM
    asset=rustywall-linux-aarch64
    if [[ -n "$binary" ]]; then
        cp -- "$binary" "$work/$asset"
    else
        release_url=${release_url:-$default_release_url}
        [[ "$release_url" == https://* ]] || fail 'Use a release installer, --binary, or --release-url with an HTTPS address.'
        for stage in "$asset" "$asset.sha256"; do
            curl --proto '=https' --proto-redir '=https' -fSL --retry 2 --connect-timeout 10 --max-time 180 \
                --output "$work/$stage" "${release_url%/}/$stage"
        done
        local expected actual
        read -r expected _ < "$work/$asset.sha256" || fail 'Could not read the release checksum.'
        read -r actual _ < <(sha256sum "$work/$asset")
        [[ "$expected" == "$actual" ]] || fail 'The release binary checksum does not match.'
    fi
    [[ $(LC_ALL=C file -b -- "$work/$asset") == 'ELF 64-bit LSB '*executable', ARM aarch64,'* ]] ||
        fail 'The binary must be an ARM64 Linux executable.'

    write_units
    lightdm_autologin > "$work/lightdm.conf"
    sudo -v
    target=$(systemctl get-default)

    remember_install_file previous.service "$unit" sudo
    remember_install_file previous.binary "$install_dir/rustywall"
    rollback_pending=true
    if [[ ! -d "$data_dir" ]]; then
        mkdir -m 0700 -- "$data_dir"
        created_data=true
    fi
    if ! install_binary "$work/$asset" ||
        ! sudo install -D -m 0644 -- "$work/$app_service" "$unit" ||
        ! sudo systemctl daemon-reload; then
        fail 'Could not install the RustyWall service.'
    fi
    app_restarted=true
    if ! sudo systemctl restart "$app_service" || ! wait_for_calendar; then
        fail "RustyWall did not start. See sudo journalctl -u $app_service -n 30."
    fi

    remember_install_file previous.kiosk-launcher "$install_dir/$kiosk_launcher"
    install -m 0755 -- "$work/$kiosk_launcher" "$install_dir/$kiosk_launcher"
    remember_install_file previous.kiosk-service "$install_dir/$kiosk_service"
    install -m 0644 -- "$work/$kiosk_service" "$install_dir/$kiosk_service"
    mkdir -p -- "${kiosk_unit%/*}"
    if [[ ! -L "$kiosk_unit" ]]; then
        remember_install_file previous.kiosk-unit "$kiosk_unit"
        ln -s -- "$install_dir/$kiosk_service" "$kiosk_unit"
    fi
    remember_install_file previous.lightdm "$lightdm_config" sudo
    sudo install -D -m 0644 -- "$work/lightdm.conf" "$lightdm_config"
    if [[ "$target" != graphical.target ]]; then
        if [[ "$target" == *.target && ! -e "$install_dir/previous-default-target" && ! -L "$install_dir/previous-default-target" ]]; then
            remember_install_file previous.target-marker "$install_dir/previous-default-target"
            printf '%s\n' "$target" > "$install_dir/previous-default-target"
        fi
        remember_install_file previous.default-target /etc/systemd/system/default.target sudo
        sudo systemctl set-default graphical.target
    fi
    install_kiosk_autostart
    if systemctl --user show-environment >/dev/null 2>&1; then
        if systemctl --user is-active --quiet "$kiosk_service"; then
            kiosk_was_active=true
        fi
        kiosk_reloaded=true
        systemctl --user daemon-reload
        systemctl --user try-restart "$kiosk_service"
    fi
    # The generated service has one WantedBy link. Restore just that link on failure.
    remember_install_file previous.service-enable "${unit%/*}/multi-user.target.wants/$app_service" sudo
    sudo systemctl enable "$app_service"
    rollback_pending=false

    printf '\nRustyWall is running at http://127.0.0.1:3030/.\n'
    printf 'Reboot to open the kiosk. Press F2 on the wall display to open Settings.\n'
    printf 'App and kiosk files live in %s. Calendar data lives in %s.\n' "$install_dir" "$data_dir"
}

main "$@"
