# Settings

[Back to RustyWall](../README.md#documentation)

## Open Settings on the Pi

With the calendar showing, press **F2** on the Pi’s keyboard. It’s on the top row. If the key controls brightness, hold **Fn** while pressing it. Use the mouse to change and save settings, then click **Back to display**. You can unplug the keyboard and mouse once the calendar is set up.

You can also open `http://127.0.0.1:3030/settings` in a browser on the Pi.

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

## Settings reference

| Section | What you can change |
| --- | --- |
| [Calendar sources](calendars-and-school-menus.md#calendar-sources) | Connect ICS or Google calendars, check sync status, and rename or color each calendar. |
| [Calendar layout](#calendar-layout) | Choose Calendar or Agenda on the wall and wrap long titles in Calendar. |
| [Weather](#weather) | Choose a forecast provider, location, and temperature unit. |
| [Appearance](#appearance) | Set scenery, lighting, colors, legend, and font sizes. |
| [Countdowns](#countdowns) | Choose upcoming events and customize their countdown labels and order. |
| [Sidebar](#sidebar) | Choose which modules appear in Calendar and Agenda. |
| [Household & chores](chores-and-rewards.md) | Enable chores, stars, or rewards and configure a parent PIN. |
| [School menus](calendars-and-school-menus.md#school-menus) | Connect meal feeds and assign breakfast and lunch to each school. |
| [Display names](#display-names) | Rename matching events from a calendar or meal feed on your display. |

### Calendar layout

Choose **Calendar** for a rolling four-week grid or **Agenda** for seven daily cards and a preview of the following week. **Wrap event titles** lets titles use up to two lines in the calendar grid. Select **Save calendar layout** to apply your changes. You can also switch the wall's active mode with **A** or the remote. The tablet has its own Calendar and Agenda controls.

### Weather

Under **Weather on the wall**, choose **Off**, **Live forecast**, or **Sample forecast**. For a live forecast, choose **National Weather Service (US)** or **Open-Meteo (worldwide)**. Enter a postal code with its two-letter country code, or enter latitude and longitude. Choose Fahrenheit or Celsius, then select **Save weather**.

Under **NWS options**, you can set a custom user agent. The wall shows current conditions and a forecast. Tablet Home shows current conditions and the day's low and high.

### Appearance

- **Background and lighting** controls seasonal scenery or a plain white background. With scenery, choose a fixed season and lighting or let RustyWall change them automatically.
- **Calendar accent** changes the highlight color. **Calendar legend** can show calendar names and colors or entries you label yourself.
- **Show version on wall display** adds the RustyWall version to the wall. Select **Save appearance** to apply these changes.
- **Typography** has separate sliders for the header, calendar grid, sidebar, and school menus. Use the preview and select **Save typography**.

### Countdowns

Open **Add countdown** and search by event or calendar. For recurring events, choose **This occurrence** for a single date or **Every occurrence** to follow the series. Edit a countdown to set its **Display name**, **Emoji**, or **Display order**. Lower numbers appear first. Leave the order blank to sort by event date.

RustyWall can display up to three countdowns on the wall and tablet Home. The space available on the wall may show fewer.

### Sidebar

Select **Today**, **Upcoming**, **Chores**, or **Reward goals** separately for wall Calendar and Agenda. Under **Shared sidebar options**, set the order of Today and Upcoming, the number of days to look ahead, and whether Today keeps elapsed events. Select **Save sidebar**. The wall hides the sidebar when there are no modules to show. The sidebar uses 16% of the display area for chores and reward goals, and 20% when it includes Today or Upcoming.

### Display names

Select a calendar or meal feed, filter its titles, and enter the display names you want. Select **Save display names**. A name applies to exact title matches in that source. Clear the field to restore the original title. The source calendar or meal feed keeps its original titles.

## Back up or move configuration

On a Pi installed with `install.sh`, keep a copy of `~/.local/share/rustywall/data/` to back up settings and local data. To move them, stop `rustywall.service` on the destination, then copy `rustywall-settings.json`, `rustywall-chores.json` if present, and the local `meals/` directory into that directory. Start the service again or reboot. Countdown selections are stored in `rustywall-settings.json`.
