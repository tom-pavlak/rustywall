# RustyWall

<img src="assets/brand/rustywall.svg" alt="" width="80" height="80">

RustyWall is a self-hosted wall calendar for your household. It runs on your own hardware and shows calendars, weather, countdowns, and optional school menus on one screen. On a Raspberry Pi, the calendar can open full screen when the Pi starts.

## Screenshots

Both views use sample data.

### Calendar

![Calendar view with color-coded events, a weather forecast, and school meals](assets/screenshots/calendar.webp)

### Agenda

![Agenda view with seven daily cards, a next-week preview, and school meals](assets/screenshots/agenda.webp)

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

You can [open Settings on the Pi](#open-settings) or [open Settings from another device](#open-settings-from-another-device).

If the mouse pointer stays visible on the wall, see [Hide the kiosk pointer](#hide-the-kiosk-pointer).

## Open Settings

With the calendar showing, press **F2** on the Pi’s keyboard. It’s on the top row. If the key controls brightness, hold **Fn** while pressing it. Use the mouse to change and save settings, then click **Back to display**. You can unplug the keyboard and mouse once the calendar is set up.

In **Calendar layout**, choose **Calendar** for the rolling calendar or **Agenda** for the next seven days and a preview of the following week. Press **A** on the display to switch views. RustyWall remembers the active mode.

## Set up your calendars

If your calendar provider gives you a subscription link, open **Settings → Calendar sources → Add ICS feed**. Paste the link and click **Add feed**. RustyWall accepts subscription links that start with `https://` or `webcal://`.

### Google Calendar

1. In Google Cloud, create a **Desktop app** OAuth client and enable the **Google Calendar API** in the same project. For one Google account, use Google's **Personal mode** and sign in later with the Google account that created that project. [Personal mode setup](https://support.google.com/cloud/answer/15544987?hl=en#zippy=%2Cquick-setup-for-personal-use-personal-mode) · [Desktop app credentials](https://developers.google.com/workspace/guides/create-credentials#desktop-app) · [Enable the Calendar API](https://developers.google.com/workspace/guides/enable-apis#calendar-api)
2. [Open Settings on the Pi](#open-settings). Open **Calendar sources → Google Calendar → Connect Google**, enter the **Client ID** and **Client secret**, then click **Sign in with Google** and grant calendar access. You can also sign in through an [SSH tunnel on port 3030](#open-settings-over-ssh).
3. Back in Settings, select **Add Google calendars** and click **Add** beside each calendar you want to display. The list includes calendars shared with the signed-in account.

### School menus

1. In **Settings → School menus → Meal feeds → Add meal feed**, paste the provider's HTTPS or `webcal://` iCalendar feed and click **Add feed**. For a local file, put it in `~/.local/share/rustywall/data/meals/` on the Pi and enter its filename, such as `lunch.ics`.
2. Under **Add school**, enter the school name and select its **Breakfast** and **Lunch** feeds. You can also select an existing calendar source. Click **Add school**, or **Save school** when editing an existing menu.

Calendar shows school menus beneath the weekday columns of its first displayed week. Agenda shows meals at the bottom of each daily card. Use Previous and Next on the display remote to browse menus alongside calendar events.

Use **Meal feeds → Remove feed** to stop importing a feed and clear its school assignments. A feed also connected under **Calendar sources** stays available to school menus through that connection. Local `.ics` files stay on disk.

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

## Open Settings from another device

### Open Settings over SSH

Run this on your computer. Replace `USER@HOST` with your Pi username and its local or Tailscale hostname.

```sh
ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:3030:127.0.0.1:3030 USER@HOST
```

Leave the terminal open and visit `http://127.0.0.1:3030/settings` in your computer's browser. For routine settings, if local port `3030` is in use, change the first `3030` in the command and the browser address to `3031`. Google sign-in requires local port `3030`.

### Open Settings over Tailscale

With Tailscale already set up on the Pi, run the command below. Anyone allowed to open the Tailscale address can view the calendar and change its settings. Grant access only to people who manage the display. Use [Tailscale Serve](https://tailscale.com/docs/features/tailscale-serve) for this private address.

```sh
sudo tailscale serve --bg 3030
```

Connect your phone or computer to the same tailnet. Open the printed HTTPS address with `/settings` appended.

Use **Add to Home Screen** from your phone’s browser while Settings is open to save the gear-badged shortcut. Save the calendar display separately from the root address for the plain calendar icon.

## Use the display remote

Open `http://127.0.0.1:3030/remote` on the Pi, or append `/remote` to the existing Tailscale Serve HTTPS address on your phone or tablet. The remote switches between Calendar and Agenda and browses up to four weeks in either direction. Navigation returns to the current period after five minutes, while the display mode stays selected.

For a Tailscale address that serves the remote controls alone, mount the remote path on a dedicated HTTPS port and grant household members access to that port. Keep any full-site Serve address restricted to administrators.

```sh
sudo tailscale serve --bg --https=8443 --set-path=/remote http://127.0.0.1:3030/remote
```

Use the printed HTTPS address ending in `/remote`. Settings remain available through your existing local or administrative access.

Use **Add to Home Screen** from your phone’s browser while the remote is open to save a shortcut that opens the remote directly.

## Set up household chores

Enable chores and, optionally, stars in **Settings → Household & chores**. Use **Settings → Sidebar** to choose whether chores appear in Calendar, Agenda, or both. Then open **Chores → Manage** on the remote to add household members, set chore schedules, and choose how many stars a chore earns. Assign a chore to **Anyone** to let members claim it.

To require a parent PIN, open protected Settings and choose **Household & chores → Parent PIN → Configure**. The PIN works over localhost HTTP, including an SSH tunnel, and over Tailscale Serve HTTPS. Parent mode locks after 15 minutes or when you tap **Done**. The server accepts five PIN submissions per 60-second window across all remotes. Keep the full-site HTTPS address restricted to administrators and share the remote-only Serve address with household members. With the PIN off, anyone who can open that remote can use Manage.

Daily and selected-day chores renew at midnight in the display’s local timezone. Weekly chores renew on Sunday, alongside the calendar’s week boundary. One-time chores stay open until completed. The local `rustywall-chores.json` file sits alongside the settings file and contains the household configuration, claims, completion history, and star ledger. Back it up with the rest of your data.

### Set up rewards and goals

With stars enabled, use **Manage → Manage stars** on the remote to award or remove stars. Turn on **Enable rewards** in **Settings → Household & chores** to add rewards or a family goal from **Manage**. Chore earnings and manual awards automatically advance the unfinished family goal. Members keep those stars and can choose a personal goal or spend them in **Rewards**. Use **Recent activity** in **Manage** to review and reverse accidental awards or redemptions.

Use **Settings → Sidebar** to show **Reward goals** in Calendar, Agenda, or both. The sidebar uses 16% of the display area for chores and reward goals, and 20% when it includes Today or Upcoming. The wall shows active goals and keeps an achieved family goal visible until it is cleared or replaced. Turning rewards or stars off preserves reward definitions, goals, and history in the household file.

## Maintenance

- The Pi install keeps the program, kiosk profile, and data under `~/.local/share/rustywall/`. Rerun the installer as the same user to update RustyWall while keeping `data/`.
- Before adding its startup entry, the installer saves a copy of the labwc autostart file, if present, to `~/.local/share/rustywall/autostart.backup`.
- Uninstall removes the RustyWall services, the labwc startup entry, and the matching LightDM auto-login file. It restores the saved boot target if the Pi still uses the graphical target. It keeps the kiosk browser profile and any autostart backup.
- To bring settings from another machine, stop `rustywall.service`, then copy `rustywall-settings.json` and the local `meals/` calendars into `~/.local/share/rustywall/data/`. Countdown selections are included in the settings file. Start the service again or reboot.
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
