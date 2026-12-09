# Display modes

[Back to RustyWall](../README.md#documentation)

| View | Path | Use it to |
| --- | --- | --- |
| Wall display | `/` | See the household schedule at a glance. |
| Tablet | `/tablet` | Browse dates and interact with chores and rewards on a shared screen. |
| Display remote | `/remote` | Control the wall and manage household chores and rewards. |

## Wall display

**Calendar** shows four weeks. **Agenda** shows seven daily cards and a preview of the following week. Press **A** on the wall to switch views, or use the display remote. RustyWall remembers the wall's active mode.

## Tablet

Open `http://127.0.0.1:3030/tablet` on the Pi, or append `/tablet` to your existing full-site Tailscale Serve HTTPS address. Home shows today's and tomorrow's events and school meals, your selected countdowns, and household chores. When chores are off, the third card shows upcoming events.

Use the Calendar tab to switch between Calendar and Agenda and browse weeks. Scroll the Calendar grid to see all four weeks and tap an event for its date and time. The tablet keeps its own view and dates.

Open **Chores & rewards** to see a household member’s chores, star balance, and rewards together. Select a member at the top to switch both panels. The tab is labeled **Chores** when rewards are off. Chore completions and reward activity update the shared household.

## Display remote

Open `http://127.0.0.1:3030/remote` on the Pi, or append `/remote` to your existing Tailscale Serve HTTPS address on your phone or tablet. The remote switches between Calendar and Agenda and browses up to four weeks in either direction. Navigation returns to the current period after five minutes, while the display mode stays selected.

![Phone remote showing the active Calendar mode, an Agenda button, and week navigation with sample dates](../assets/screenshots/phone-remote.webp)

For a Tailscale address that serves the remote controls alone, mount the remote path on a dedicated HTTPS port and grant household members access to that port. Keep any full-site Serve address restricted to administrators.

```sh
sudo tailscale serve --bg --https=8443 --set-path=/remote http://127.0.0.1:3030/remote
```

Use the printed HTTPS address ending in `/remote`. Settings remain available through your existing local or administrative access.

Use **Add to Home Screen** from your phone’s browser while the remote is open to save a shortcut that opens the remote directly.

See [Settings over Tailscale](settings.md#open-settings-over-tailscale) for full-site access or [Chores and rewards](chores-and-rewards.md) for household setup.
