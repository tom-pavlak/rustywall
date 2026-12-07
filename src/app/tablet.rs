use chrono::{DateTime, Datelike, Days, Local, NaiveDate};
use leptos::prelude::*;
use serde::Deserialize;

use crate::{
    appearance::DisplayMode,
    calendar::{DAYS_PER_WEEK, Event, rolling_weeks},
    countdown,
};

use super::{
    DisplayData, LegendEntry, board_heading, board_style, calendar_grid, calendar_header,
    calendar_legend, countdowns, display_events,
    icons::{Icon, icon},
    meals, remote, rewards, sidebar, weather, weekly_agenda,
};

pub const SCRIPT: &str = concat!(
    include_str!("remote-chores.js"),
    "\n",
    include_str!("remote-rewards.js"),
    "\n",
    include_str!("tablet.js"),
);

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Tab {
    #[default]
    Home,
    Calendar,
    #[serde(alias = "rewards")]
    Chores,
}

impl Tab {
    fn key(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Calendar => "calendar",
            Self::Chores => "chores",
        }
    }
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(default)]
pub struct Navigation {
    view: Tab,
    mode: DisplayMode,
    date: Option<NaiveDate>,
}

impl Navigation {
    fn link(self, view: Tab) -> String {
        let mut query = Vec::new();
        if view != Tab::Home {
            query.push(format!("view={}", view.key()));
        }
        if self.mode != DisplayMode::Calendar {
            query.push(format!("mode={}", self.mode.key()));
        }
        if let Some(date) = self.date {
            query.push(format!("date={date}"));
        }
        if query.is_empty() {
            "/tablet".into()
        } else {
            format!("/tablet?{}", query.join("&"))
        }
    }
}

pub fn page(
    data: DisplayData<'_>,
    now: DateTime<Local>,
    mut navigation: Navigation,
) -> impl IntoView + use<> {
    let today = now.date_naive();
    let chores_enabled = data.household.enabled;
    let rewards_enabled = data.household.rewards_enabled();
    if navigation.view == Tab::Chores && !chores_enabled {
        navigation.view = Tab::Home;
    }
    let tab = navigation.view;
    let chores_label = if rewards_enabled {
        "Chores & rewards"
    } else {
        "Chores"
    };
    let limit = Days::new(crate::remote::NAVIGATION_DAYS);
    let bounds = today - limit..=today + limit;
    navigation.date = navigation
        .date
        .filter(|date| bounds.contains(date) && *date != today);
    let anchor = navigation.date.unwrap_or(today);

    let typography = data.appearance.typography;
    let appearance = data.appearance.at(now);
    let accent = data.appearance.calendar_accent.as_deref();
    let style = board_style(&appearance, typography, accent);
    let header = calendar_header(
        data.sources,
        data.meals,
        now,
        tab == Tab::Calendar && data.appearance.show_calendar_legend,
        data.custom_legend,
    );
    let source_status = || {
        header.source_label.map(|label| {
            view! {
                <p class="tablet-source-status" title=header.issues.clone()>{label}</p>
            }
        })
    };
    let countdowns =
        (tab == Tab::Home).then(|| countdown::for_display(data.selections, data.sources, &now));
    let show_event_dialog = tab == Tab::Calendar && navigation.mode == DisplayMode::Calendar;
    let content = match tab {
        Tab::Home => {
            let events_on =
                display_events(data.sources, data.colors, data.names, DisplayMode::Agenda);
            let weeks = rolling_weeks(today, events_on);
            let schools = meals::school_menus(data.meals);
            let daily_cards = weeks
                .iter()
                .flatten()
                .filter(|day| day.date >= today)
                .zip(["Today", "Tomorrow"])
                .map(|(day, title)| {
                    weekly_agenda::daily_card(day, today, &schools, data.names, Some(title))
                })
                .collect_view();
            let next = (!chores_enabled).then(|| {
                sidebar::upcoming(&weeks, today, 2, data.sidebar.lookahead.max(2), "Coming up")
            });
            let goals = data.household.reward_goals();
            let family = goals
                .as_ref()
                .and_then(|goals| goals.family.as_ref())
                .map(rewards::family_row);
            view! {
                <div class="tablet-home">
                    <div class="tablet-home-events" data-tablet-part="home-events">
                        {daily_cards}
                        {next}
                    </div>
                    {chores_enabled.then(|| view! {
                        <section class="tablet-home-chores" aria-labelledby="tablet-chores-heading">
                            <h2 id="tablet-chores-heading">"Chores"</h2>
                            <div class="tablet-chore-groups" data-tablet-home-chores tabindex="0" aria-label="Household chores">
                                <p class="remote-chore-loading" role="status">"Loading chores…"</p>
                            </div>
                            <p class="remote-feedback" data-tablet-feedback role="status" hidden></p>
                            <div class="tablet-family-goal" data-tablet-part="goal">{family}</div>
                        </section>
                    })}
                    <div class="tablet-home-status" data-tablet-part="home-status">{source_status()}</div>
                </div>
            }.into_any()
        }
        Tab::Calendar => {
            let events_on = display_events(data.sources, data.colors, data.names, navigation.mode);
            let weeks = rolling_weeks(anchor, events_on);
            let display = match navigation.mode {
                DisplayMode::Calendar => {
                    let (grid, _) = calendar_grid(
                        &weeks,
                        typography,
                        false,
                        data.wrap_event_titles,
                        today,
                        true,
                    );
                    grid.into_any()
                }
                DisplayMode::Agenda => {
                    let schools = meals::school_menus(data.meals);
                    weekly_agenda::view(&weeks, anchor, today, &schools, data.names).into_any()
                }
            };
            view! {
                <div class="tablet-calendar" data-tablet-part="calendar">
                    {calendar_toolbar(navigation, anchor, &bounds, header.legend)}
                    {source_status()}
                    {display}
                </div>
            }
            .into_any()
        }
        Tab::Chores => view! {
            <div class="remote tablet-household" data-shared-members>
                <h1 class="tablet-household-title">{chores_label}</h1>
                {remote::members()}
                <p class="remote-feedback" data-tablet-feedback role="status" hidden></p>
                <div class="tablet-household-panels" class:tablet-household-with-rewards=rewards_enabled>
                    {remote::chores_screen(false, false)}
                    {rewards_enabled.then(|| remote::rewards_screen(false, false))}
                </div>
            </div>
        }
        .into_any(),
    };

    view! {
        <!DOCTYPE html>
        <html lang="en">
            <head>
                <meta charset="utf-8"/>
                <meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover"/>
                <meta name="rustywall-refresh" content=header.refresh.unwrap_or(60).to_string()/>
                <title>"RustyWall Tablet"</title>
                <link rel="icon" type="image/svg+xml" href="/brand/favicon.svg"/>
                <link rel="apple-touch-icon" href="/brand/calendar-192.png"/>
                <link rel="stylesheet" href="/remote/style.css"/>
                <link rel="stylesheet" href="/style.css"/>
                <link rel="stylesheet" href="/tablet/style.css"/>
                <script defer src="/tablet/app.js"></script>
            </head>
            <body class="tablet-display">
                <main class="board tablet" data-tablet-view=tab.key()
                    data-chores-enabled=chores_enabled.then_some("")
                    data-rewards-enabled=rewards_enabled.then_some("")
                    data-background=appearance.background data-season=appearance.season
                    data-light=appearance.light data-custom-accent=accent.is_some().then_some("")
                    data-calendar-enlarged=(typography.calendar.factor() > 1.0).then_some("")
                    style=style>
                    {(tab == Tab::Home).then(|| view! {
                        <header class="board-header tablet-header" data-tablet-part="header">
                            {board_heading(now, false, Vec::new())}
                            {countdowns.as_ref().and_then(|items| countdowns::panel(items, now, data.names))}
                            {weather::compact_panel(data.forecast.0, now, data.forecast.1)}
                        </header>
                    })}
                    <div class="remote-content tablet-content" tabindex="0" role="region" aria-label="Tablet content">
                        {content}
                        <noscript>
                            {chores_enabled.then(|| view! { <p class="tablet-source-status">"Enable JavaScript to use chores and rewards."</p> })}
                        </noscript>
                    </div>
                    <nav class="tablet-tabs" aria-label="Tablet">
                        {tab_link(navigation, Tab::Home, "Home", Icon::Home)}
                        {tab_link(navigation, Tab::Calendar, "Calendar", Icon::Calendar)}
                        {chores_enabled.then(|| {
                            let symbol = if rewards_enabled { Icon::Star } else { Icon::Chores };
                            tab_link(navigation, Tab::Chores, chores_label, symbol)
                        })}
                    </nav>
                    {show_event_dialog.then(event_dialog)}
                    {remote::star_template()}
                </main>
            </body>
        </html>
    }
}

fn tab_link(navigation: Navigation, tab: Tab, label: &'static str, symbol: Icon) -> impl IntoView {
    view! {
        <a href=navigation.link(tab) aria-current=(navigation.view == tab).then_some("page")>
            {icon(symbol)}<span>{label}</span>
        </a>
    }
}

fn calendar_toolbar(
    navigation: Navigation,
    anchor: NaiveDate,
    bounds: &std::ops::RangeInclusive<NaiveDate>,
    legend: Vec<LegendEntry>,
) -> impl IntoView {
    let (start, end) = crate::remote::date_range(navigation.mode, anchor);
    let heading = match navigation.mode {
        DisplayMode::Calendar => anchor.format("%B %Y").to_string(),
        DisplayMode::Agenda if start.year() == end.year() => {
            format!("{} – {}", start.format("%b %-d"), end.format("%b %-d, %Y"))
        }
        DisplayMode::Agenda => {
            format!(
                "{} – {}",
                start.format("%b %-d, %Y"),
                end.format("%b %-d, %Y")
            )
        }
    };
    let week = Days::new(DAYS_PER_WEEK as u64);
    let previous = anchor - week;
    let next = anchor + week;
    let today = Navigation {
        date: None,
        ..navigation
    }
    .link(Tab::Calendar);
    view! {
        <header class="tablet-calendar-toolbar">
            <div class="tablet-calendar-context">
                <h1 class="tablet-calendar-heading">{heading}</h1>
                {(!legend.is_empty()).then(|| calendar_legend(legend))}
            </div>
            <nav class="tablet-calendar-modes" aria-label="Calendar view">
                {[DisplayMode::Calendar, DisplayMode::Agenda].map(|mode| {
                    let href = Navigation { mode, ..navigation }.link(Tab::Calendar);
                    let label = if mode == DisplayMode::Calendar { "Calendar" } else { "Agenda" };
                    view! { <a href=href aria-current=(navigation.mode == mode).then_some("page")>{label}</a> }
                })}
            </nav>
            <nav class="tablet-period" aria-label="Date navigation">
                {week_link(navigation, previous, bounds.contains(&previous), true)}
                <a href=today class="tablet-return-today">"Today"</a>
                {week_link(navigation, next, bounds.contains(&next), false)}
            </nav>
        </header>
    }
}

fn week_link(
    navigation: Navigation,
    date: NaiveDate,
    available: bool,
    previous: bool,
) -> impl IntoView {
    let label = if previous {
        "Previous week"
    } else {
        "Next week"
    };
    let class = if previous {
        "tablet-previous"
    } else {
        "tablet-next"
    };
    let href = available.then(|| {
        Navigation {
            date: Some(date),
            ..navigation
        }
        .link(Tab::Calendar)
    });
    view! {
        <a class=class href=href aria-label=label aria-disabled=(!available).then_some("true") role=(!available).then_some("link")>
            {icon(Icon::Chevron)}
        </a>
    }
}

fn event_dialog() -> impl IntoView {
    view! {
        <dialog class="tablet-event-dialog" data-tablet-event-dialog
            aria-labelledby="tablet-event-title" aria-describedby="tablet-event-when">
            <h2 id="tablet-event-title"></h2>
            <p id="tablet-event-when"></p>
            <form method="dialog">
                <button type="submit" autofocus>"Close"</button>
            </form>
        </dialog>
    }
}

pub(super) fn event_when(event: &Event, date: NaiveDate) -> String {
    const DATE: &str = "%A, %B %-d, %Y";
    const TIME: &str = "%-I:%M %p";

    if let Some(timing) = event.timing {
        let start = timing.start.with_timezone(&Local);
        let end = timing.end.with_timezone(&Local);
        let day = start.format(DATE);
        let start_time = start.format(TIME);
        if timing.end <= timing.start {
            return format!("{day} · {start_time}");
        }
        let end_time = end.format(TIME);
        return if start.date_naive() == end.date_naive() {
            format!("{day} · {start_time}–{end_time}")
        } else {
            format!("{day}, {start_time} – {}, {end_time}", end.format(DATE))
        };
    }

    let day = date.format(DATE);
    if let Some(time) = event.start {
        format!("{day} · {}", time.format(TIME))
    } else if let Some(span) = event.span {
        format!(
            "{} – {} · All day",
            span.first.format(DATE),
            span.last.format(DATE)
        )
    } else {
        format!("{day} · All day")
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;
    use crate::calendar::EventTiming;

    #[test]
    fn event_details_use_actual_dates_and_do_not_invent_end_times() {
        let start = Local.with_ymd_and_hms(2026, 12, 31, 23, 0, 0).unwrap();
        let end = Local.with_ymd_and_hms(2027, 1, 1, 1, 30, 0).unwrap();
        let first = start.date_naive();
        let last = end.date_naive();
        let mut continued = Event::feed_on("Get together", Some(start.time()), first, last, last);
        continued.timing = Some(EventTiming {
            start: start.to_utc(),
            end: end.to_utc(),
        });
        assert_eq!(
            event_when(&continued, last),
            "Thursday, December 31, 2026, 11:00 PM – Friday, January 1, 2027, 1:30 AM"
        );
        let mut single = Event::feed_on("Reminder", Some(start.time()), first, first, first);
        single.timing = Some(EventTiming {
            start: start.to_utc(),
            end: start.to_utc(),
        });
        assert_eq!(
            event_when(&single, first),
            "Thursday, December 31, 2026 · 11:00 PM"
        );
        let all_day = Event::feed_on("School break", None, first, last, first);
        assert_eq!(
            event_when(&all_day, first),
            "Thursday, December 31, 2026 – Friday, January 1, 2027 · All day"
        );
    }
}
