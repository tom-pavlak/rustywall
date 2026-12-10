# Chores and rewards

[Back to RustyWall](../README.md#documentation)

## Set up chores

1. In **Settings → Household & chores**, turn on **Enable chores** and, optionally, **Enable stars**. Select **Save options**.
2. On the remote, open **Chores → Manage** to add members, set chore schedules, and choose how many stars a chore earns. Assign a chore to **Anyone** to let members claim it.
3. To show chores on the wall, enable the **Chores** module for Calendar, Agenda, or both in [Sidebar settings](settings.md#sidebar).

## Parent PIN

To require a parent PIN, [open Settings](settings.md#open-settings-on-the-pi) and choose **Household & chores → Parent PIN → Configure**. The PIN works over localhost HTTP, including an SSH tunnel, and over Tailscale Serve HTTPS. Parent mode locks after 15 minutes or when you tap **Done**. The server accepts five PIN submissions per 60-second window across all remotes. Keep the full-site HTTPS address restricted to administrators and share the [remote-only Serve address](display-modes.md#display-remote) with household members. With the PIN off, anyone who can open that remote can use Manage.

## Chore schedules and saved data

Daily and selected-day chores renew at midnight in the display’s local timezone. Weekly chores renew on Sunday, alongside the calendar’s week boundary. One-time chores stay open until completed. The local `rustywall-chores.json` file sits alongside the settings file and contains the household configuration, claims, completion history, and star ledger. [Back it up with the rest of your data](settings.md#back-up-or-move-configuration).

## Set up rewards and goals

With stars enabled, use **Manage → Manage stars** on the remote to award or remove stars. Turn on **Enable rewards** in **Settings → Household & chores** to add rewards or a family goal from **Manage**. Chore earnings and manual awards automatically advance the unfinished family goal. Members keep those stars and can choose a personal goal or spend them in **Rewards** on the remote or **Chores & rewards** on the tablet. Use **Recent activity** in **Manage** to review and reverse accidental awards or redemptions.

When you remove stars in **Manage stars**, select **Also remove stars from the family goal** to apply the deduction to an unfinished goal. Family progress can drop to zero. Leave the option unchecked to adjust the member’s personal balance alone.

Use **Settings → Sidebar** to show **Reward goals** in Calendar, Agenda, or both. The wall shows active goals and keeps an achieved family goal visible until it is cleared or replaced. Turning rewards or stars off preserves reward definitions, goals, and history in the household file.
