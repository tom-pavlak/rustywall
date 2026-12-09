# RustyWall

<img src="assets/brand/rustywall.svg" alt="" width="80" height="80">

RustyWall is a self-hosted wall calendar for your household. It runs on your own hardware and shows calendars, weather, countdowns, and optional school menus on one screen. On a Raspberry Pi, the calendar can open full screen when the Pi starts.

## Screenshots

All screenshots use sample data.

### Calendar

![Calendar view with color-coded events, a weather forecast, and school meals](assets/screenshots/calendar.webp)

### Agenda

![Agenda view with seven daily cards, a next-week preview, and school meals](assets/screenshots/agenda.webp)

### Tablet Home

![Landscape tablet view showing Today and Tomorrow with school meals, chores, a family goal, weather, and a countdown](assets/screenshots/tablet-home.webp)

## Install on Raspberry Pi

Connect the Pi to a monitor or TV over HDMI and make sure it has internet access. You can [install on the Pi](#local-install-on-the-pi) with a keyboard and mouse, or [install over SSH](#remote-install-over-ssh) from another computer.

### Get the Pi ready

Use **Raspberry Pi OS (64-bit)** with the desktop. RustyWall uses the default desktop session (labwc) and the Chromium browser. RustyWall has been tested in daily use on a Raspberry Pi 3 Model B. Raspberry Pi 4 and 5 also support the 64-bit OS. [Raspberry Pi OS compatibility](https://www.raspberrypi.com/documentation/computers/os.html#architecture)

If the Pi already runs that desktop, choose either installation method below. If you’re starting with a blank microSD card, use Raspberry Pi Imager on your computer to install the operating system. Set your Pi username, password, and Wi-Fi in Imager, or do it on the Pi’s first boot. [Raspberry Pi desktop setup](https://www.raspberrypi.com/documentation/computers/getting-started.html#standard-desktop-setup)

The installer uses `sudo` to install and enable the calendar service and set up automatic desktop sign-in. It may also change the Pi to start the desktop at boot.

If the Pi already runs a kiosk, back up `~/.config/labwc/autostart` before installing RustyWall so you can restore the previous startup setup.

### Local install on the Pi

1. On the Pi, open the [latest release](https://github.com/tom-pavlak/rustywall/releases/latest) in Chromium and download **install.sh** from **Assets**. Save it in **Downloads**.
2. Open **Terminal** on the Pi’s desktop, or press **Ctrl+Alt+T**. Paste this command with **Ctrl+Shift+V**, then press **Enter**.

   ```sh
   bash ~/Downloads/install.sh
   ```

3. If Terminal asks for your password, type your Pi password and press **Enter**. The characters stay hidden as you type. When you see **RustyWall is running**, use the desktop menu to restart the Pi.

### Remote install over SSH

1. Enable **SSH** in Raspberry Pi Imager under **Customisation → Remote Access**. If Raspberry Pi OS is already installed, enable SSH on the Pi from **Preferences → Control Centre → Interfaces**. [Raspberry Pi SSH setup](https://www.raspberrypi.com/documentation/computers/remote-access.html#enable-the-ssh-server)
2. On another computer on the same network, open a terminal and connect to the Pi. Replace `USER` with the Pi account you want to use for the display, and `HOST` with the Pi’s address, such as `raspberrypi.local`.

   ```sh
   ssh USER@HOST
   ```

   If you enabled password authentication, enter the Pi user’s password when prompted.

3. In the SSH terminal, download the installer from the latest release.

   ```sh
   curl -fL https://github.com/tom-pavlak/rustywall/releases/latest/download/install.sh \
     -o "$HOME/rustywall-install.sh"
   ```

4. Once the download completes, you can inspect the script in a text editor. Run it from the same SSH terminal.

   ```sh
   bash "$HOME/rustywall-install.sh"
   ```

5. When you see **RustyWall is running**, restart the Pi. The SSH session closes as the Pi restarts.

   ```sh
   sudo reboot
   ```

### After installation

The Pi signs in to your desktop account automatically and opens RustyWall full screen. You’ll see sample events until you connect a calendar. Anyone with physical access to the Pi and a keyboard can use that desktop account.

If the mouse pointer stays visible on the wall, see [Hide the kiosk pointer](#hide-the-kiosk-pointer).

## Documentation

- [Settings](docs/settings.md) covers local and remote access, display options, weather, countdowns, and more.
- [Calendars and school menus](docs/calendars-and-school-menus.md) covers ICS feeds, Google Calendar, and school meals.
- [Display modes](docs/display-modes.md) covers the wall display, tablet, and phone remote.
- [Chores and rewards](docs/chores-and-rewards.md) covers members, schedules, stars, goals, and the parent PIN.

## Update or uninstall

To get back to the desktop, press **Alt+F4** while the full-screen calendar is open.

### Update

Download [the latest installer](https://github.com/tom-pavlak/rustywall/releases/latest/download/install.sh) into **Downloads** again, replacing the old copy. Run the same command in Terminal as the same Pi user. Your calendars, settings, and other saved data carry over.

```sh
bash ~/Downloads/install.sh
```

You can also update over SSH by repeating the [SSH installation steps](#remote-install-over-ssh).

### Uninstall

Open Terminal on the Pi and run the command below. If you need a copy of `install.sh`, download [the latest installer](https://github.com/tom-pavlak/rustywall/releases/latest/download/install.sh) into **Downloads** first.

```sh
bash ~/Downloads/install.sh --uninstall
```

Restart the Pi afterward. The calendar stops opening automatically. Uninstall keeps your settings, including Google Calendar credentials and private feed links, along with your countdowns, local meal files, and the kiosk browser profile.

### Delete saved data (optional)

After uninstalling and restarting the Pi, copy anything you want to keep. Run the command below as the same desktop user who installed RustyWall. This permanently deletes the saved files listed above and any `autostart.backup` in the install directory.

```sh
rm -rI -- "$HOME/.local/share/rustywall"
```


If you’re giving the Pi to someone else, remove the Google app connection you created for RustyWall and rotate private calendar or meal feed links where your provider supports it. [Manage app connections in your Google Account](https://support.google.com/accounts/answer/13533235?hl=en)

## Maintenance

- The Pi install keeps the program, kiosk profile, and data under `~/.local/share/rustywall/`. Rerun the installer as the same user to update RustyWall while keeping `data/`.
- Before adding its startup entry, the installer saves a copy of the labwc autostart file, if present, to `~/.local/share/rustywall/autostart.backup`.
- Uninstall removes the RustyWall services, the labwc startup entry, and the matching LightDM auto-login file. It restores the saved boot target if the Pi still uses the graphical target. It keeps the kiosk browser profile and any autostart backup.
- See [Back up or move configuration](docs/settings.md#back-up-or-move-configuration) when moving to another machine.
- `systemctl --user restart rustywall-kiosk.service` relaunches the kiosk from SSH once the desktop is running. Use `journalctl --user -u rustywall-kiosk.service` for its logs and `sudo journalctl -u rustywall.service` for server logs.

### Hide the kiosk pointer

The calendar hides the pointer over the page. If it stays visible after boot, try moving the mouse once. For a wall display without a mouse, you can have labwc hide it automatically when the kiosk starts.

1. If `wtype` is missing, install it on the Pi with `sudo apt install wtype`.
2. If **Alt+Super+H** already hides your pointer, skip to step 3. Otherwise, open `~/.config/labwc/rc.xml`. If it doesn’t exist, create `~/.config/labwc/` and copy `/etc/xdg/labwc/rc.xml` there first. Add this binding inside the existing `<keyboard>` section. [Labwc HideCursor action](https://labwc.github.io/labwc-actions.5.html)

   ```xml
   <keybind key="A-W-h">
     <action name="HideCursor" />
   </keybind>
   ```

3. Run `systemctl --user edit rustywall-kiosk.service`. Add the following above the discard marker, then save and reboot.

   ```ini
   [Service]
   ExecStartPost=-/bin/sh -c 'sleep 10; /usr/bin/wtype -M alt -M logo -k h -m logo -m alt'
   ```

## Development

RustyWall is an independently maintained open-source project developed with substantial assistance from AI coding tools, including OpenAI Codex.

Its architecture, design, feature decisions, and release process are human-directed. The software is actively used in a real household and tested on Raspberry Pi hardware.

Contributions are welcome, including AI-assisted contributions, provided contributors understand their changes, verify their correctness, and take responsibility for maintaining them.

From a checkout on Linux or macOS, run `cargo run --locked` and open `http://127.0.0.1:3030/`. A fresh checkout shows sample events until you connect a calendar.

Open a pull request against `main` for changes. Run the same checks locally that GitHub runs on pull requests.

```sh
bash -n install.sh
cargo fmt --all --check
cargo test --locked --all-features
```

### Test an unreleased build on a Pi

Run **Build Raspberry Pi release** manually in GitHub Actions. Copy `install.sh` and `rustywall-linux-aarch64` from the ARM64 artifact to the same directory on the Pi. Run the installer from that directory.

```sh
bash install.sh --binary ./rustywall-linux-aarch64
```

For a build from source on the Pi, run `cargo build --locked --release` and pass `--binary target/release/rustywall` to the installer.

## License

RustyWall is licensed under the [MIT License](LICENSE). The bundled Lato fonts are distributed under the [SIL Open Font License](assets/fonts/lato/OFL.txt). The Raspberry Pi release includes third-party dependency notices. Its binary prints these along with the RustyWall and Lato licenses when run with `--licenses`.
