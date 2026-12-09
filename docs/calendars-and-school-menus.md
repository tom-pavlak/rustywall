# Calendars and school menus

[Back to RustyWall](../README.md#documentation)

## Calendar sources

If your calendar provider gives you a subscription link, open **Settings → Calendar sources → Add ICS feed**. Paste the link and click **Add feed**. RustyWall accepts subscription links that start with `https://` or `webcal://`.

### Google Calendar

1. In Google Cloud, create a **Desktop app** OAuth client and enable the **Google Calendar API** in the same project. For one Google account, use Google's **Personal mode** and sign in later with the Google account that created that project. [Personal mode setup](https://support.google.com/cloud/answer/15544987?hl=en#zippy=%2Cquick-setup-for-personal-use-personal-mode) · [Desktop app credentials](https://developers.google.com/workspace/guides/create-credentials#desktop-app) · [Enable the Calendar API](https://developers.google.com/workspace/guides/enable-apis#calendar-api)
2. [Open Settings on the Pi](settings.md#open-settings-on-the-pi). Open **Calendar sources → Google Calendar → Connect Google**, enter the **Client ID** and **Client secret**, then click **Sign in with Google** and grant calendar access. You can also sign in through an [SSH tunnel on port 3030](settings.md#open-settings-over-ssh).
3. Back in Settings, select **Add Google calendars** and click **Add** beside each calendar you want to display. The list includes calendars shared with the signed-in account.

Under **Calendar sources**, expand a connected calendar to see its sync status and last successful sync. You can set a display name or apply a custom color to every event from that calendar.

## School menus

1. In **Settings → School menus → Meal feeds → Add meal feed**, paste the provider's HTTPS or `webcal://` iCalendar feed and click **Add feed**. For a local file, put it in `~/.local/share/rustywall/data/meals/` on the Pi and enter its filename, such as `lunch.ics`.
2. Under **Add school**, enter the school name and select its **Breakfast** and **Lunch** feeds. You can also select an existing calendar source. Click **Add school**, or **Save school** when editing an existing menu.

On the wall, Calendar shows school menus beneath the weekday columns of its first displayed week. Agenda shows meals at the bottom of each daily card. Use Previous and Next on the display remote to browse menus alongside calendar events. On the tablet, meals appear on Home and Agenda.

Use **Meal feeds → Remove feed** to stop importing a feed and clear its school assignments. A feed also connected under **Calendar sources** stays available to school menus through that connection. Local `.ics` files stay on disk.
