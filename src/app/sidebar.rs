use chrono::{DateTime, Days, Local, NaiveDate, TimeZone};
use leptos::prelude::*;

use crate::{
    calendar::{Event, Week},
    settings::{Sidebar, SidebarModules, SidebarOrder},
};

use super::event_color_style;

const MAX_ROWS: usize = 80;

struct Row<'a> {
    event: &'a Event,
    elapsed: bool,
}

pub(super) fn panel(
    weeks: &[Week],
    settings: Sidebar,
    modules: SidebarModules,
    now: DateTime<Local>,
    household: Option<&super::HouseholdSidebar>,
) -> Option<impl IntoView + use<>> {
    (modules.has_calendar_modules() || household.is_some()).then(|| {
        let today = modules
            .today
            .then(|| today_module(weeks, &now, settings.show_elapsed).into_any());
        let upcoming = modules
            .upcoming
            .then(|| upcoming_module(weeks, now.date_naive(), settings.lookahead).into_any());
        let chores = household
            .and_then(|sidebar| sidebar.chores.as_ref())
            .map(|view| super::chores::wall(view, MAX_ROWS).into_any());
        let goals = household
            .and_then(|sidebar| sidebar.goals.as_ref())
            .map(|view| super::rewards::wall(view, MAX_ROWS).into_any());
        let modules = match settings.order {
            SidebarOrder::TodayFirst => [today, upcoming, chores, goals],
            SidebarOrder::UpcomingFirst => [upcoming, today, chores, goals],
        };
        view! {
            <aside class="agenda" aria-label="Sidebar">
                <div class="agenda-content">{modules.into_iter().flatten().collect_view()}</div>
            </aside>
        }
    })
}

pub(super) fn today_module(
    weeks: &[Week],
    now: &DateTime<Local>,
    show_elapsed: bool,
) -> impl IntoView + use<> {
    let events = weeks
        .iter()
        .flatten()
        .find(|day| day.date == now.date_naive())
        .map_or(&[][..], |day| day.events.as_slice());
    let (rows, total) = today_rows(events, now, show_elapsed);
    let shown = rows.len();
    let body = if rows.is_empty() {
        view! { <p class="agenda-empty">"Nothing scheduled today"</p> }.into_any()
    } else {
        event_list(rows).into_any()
    };
    module("today", "Today", total, shown, body)
}

fn today_rows<'a>(
    events: &'a [Event],
    now: &DateTime<impl TimeZone>,
    show_elapsed: bool,
) -> (Vec<Row<'a>>, usize) {
    let utc = now.to_utc();
    let time = now.time();
    let rows = events.iter().filter_map(|event| {
        let elapsed = event.timing.map_or_else(
            || event.start.is_some_and(|start| start <= time),
            |timing| timing.end <= utc,
        );
        (show_elapsed || !elapsed).then_some(Row { event, elapsed })
    });
    sorted_rows(rows, MAX_ROWS)
}

fn upcoming_module(weeks: &[Week], today: NaiveDate, lookahead: u8) -> impl IntoView + use<> {
    upcoming(weeks, today, 1, lookahead, "Upcoming")
}

pub(super) fn upcoming(
    weeks: &[Week],
    today: NaiveDate,
    first: u8,
    lookahead: u8,
    title: &'static str,
) -> impl IntoView + use<> {
    let first = today + Days::new(u64::from(first));
    let last = today + Days::new(u64::from(lookahead));
    let tomorrow = today + Days::new(1);
    let mut total = 0;
    let mut shown = 0;
    let mut groups = Vec::new();
    for day in weeks
        .iter()
        .flatten()
        .filter(|day| (first..=last).contains(&day.date))
    {
        let events = day
            .events
            .iter()
            .filter(|event| event.span.is_none_or(|span| span.first == day.date))
            .map(|event| Row {
                event,
                elapsed: false,
            });
        let (rows, count) = sorted_rows(events, MAX_ROWS - shown);
        total += count;
        shown += rows.len();
        if !rows.is_empty() {
            let label = if day.date == tomorrow {
                "Tomorrow".into()
            } else {
                day.date.format("%A, %b %-d").to_string()
            };
            let date = day.date.to_string();
            groups.push(view! {
                <section class="agenda-date" data-agenda-date>
                    <h3><time datetime=date>{label}</time></h3>
                    {event_list(rows)}
                </section>
            });
        }
    }
    let body = if groups.is_empty() {
        view! { <p class="agenda-empty">"No upcoming events"</p> }.into_any()
    } else {
        view! { <div class="agenda-dates">{groups}</div> }.into_any()
    };
    module("upcoming", title, total, shown, body)
}

fn sorted_rows<'a>(rows: impl Iterator<Item = Row<'a>>, limit: usize) -> (Vec<Row<'a>>, usize) {
    if limit == 0 {
        return (Vec::new(), rows.count());
    }
    let mut rows: Vec<_> = rows.collect();
    let total = rows.len();
    rows.sort_by(|a, b| {
        a.event
            .chronological_key()
            .cmp(&b.event.chronological_key())
    });
    rows.truncate(limit);
    (rows, total)
}

pub(super) fn module<V: IntoView + 'static>(
    kind: &'static str,
    title: &'static str,
    total: usize,
    shown: usize,
    body: V,
) -> impl IntoView + use<V> {
    view! {
        <section class="agenda-module" data-agenda-module=kind data-agenda-total=total.to_string()>
            <h2>{title}</h2>
            <div class="agenda-body">{body}</div>
            <p class="agenda-more" hidden=total == shown>{format!("+{} more", total - shown)}</p>
        </section>
    }
}

fn event_list(rows: Vec<Row<'_>>) -> impl IntoView + use<> {
    view! {
        <ul class="agenda-events">
            {rows.into_iter().map(|Row { event, elapsed }| event_row(event, elapsed)).collect_view()}
        </ul>
    }
}

pub(super) fn event_row(event: &Event, elapsed: bool) -> impl IntoView + use<> {
    let class = format!("agenda-event {}", event.category.class());
    let color = event_color_style(event.color.as_ref());
    let title = event.name().to_owned();
    view! {
        <li class=class class:agenda-elapsed=elapsed style=color data-agenda-row>
            {event.start.map(|time| view! {
                <time class="agenda-time" datetime=time.format("%H:%M").to_string()>
                    {time.format("%-I:%M %p").to_string()}
                </time>
            })}
            <span class="agenda-title">{title}</span>
        </li>
    }
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};
    use chrono_tz::America::New_York;

    use crate::{
        calendar::{EventTiming, rolling_weeks},
        ics,
    };

    use super::*;

    const EVENTS: &[u8] = b"BEGIN:VCALENDAR
VERSION:2.0
BEGIN:VEVENT
UID:overlap
DTSTART;VALUE=DATE:20261129
DTEND;VALUE=DATE:20261203
SUMMARY:Family visit
END:VEVENT
BEGIN:VEVENT
UID:morning
DTSTART:20261130T090000
DTEND:20261130T100000
SUMMARY:Breakfast
END:VEVENT
BEGIN:VEVENT
UID:open
DTSTART:20261130T110000
DTEND:20261130T130000
SUMMARY:Open studio
END:VEVENT
BEGIN:VEVENT
UID:evening
DTSTART:20261130T180000
SUMMARY:Music lesson
END:VEVENT
BEGIN:VEVENT
UID:future-span
DTSTART;VALUE=DATE:20261201
DTEND;VALUE=DATE:20261205
SUMMARY:School book fair
END:VEVENT
BEGIN:VEVENT
UID:rehearsal
DTSTART:20261202T160000
RRULE:FREQ=DAILY;INTERVAL=2;COUNT=3
SUMMARY:Rehearsal
END:VEVENT
END:VCALENDAR
";

    #[test]
    fn agenda_keeps_today_overlaps_and_shows_upcoming_starts_once() {
        let now = Local.with_ymd_and_hms(2026, 11, 30, 12, 0, 0).unwrap();
        let today = now.date_naive();
        let from = today - Days::new(1);
        let data = ics::parse(EVENTS, from, today + Days::new(28)).unwrap();
        let weeks = rolling_weeks(today, |date| {
            data.events.get(&date).cloned().unwrap_or_default()
        });
        let today_html = today_module(&weeks, &now, true).to_html();
        let titles = ["Family visit", "Breakfast", "Open studio", "Music lesson"];
        let positions = titles.map(|title| today_html.find(title).unwrap());
        assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(today_html.matches("agenda-elapsed").count(), 1);
        let filtered = today_module(&weeks, &now, false).to_html();
        assert!(!filtered.contains("Breakfast"));
        assert!(filtered.contains("Open studio"));

        let upcoming = upcoming_module(&weeks, today, 4).to_html();
        assert!(upcoming.contains("Tomorrow") && upcoming.contains("Wednesday, Dec 2"));
        assert!(!upcoming.contains("Thursday, Dec 3") && !upcoming.contains("Family visit"));
        assert_eq!(upcoming.matches("School book fair").count(), 1);
        assert_eq!(upcoming.matches("Rehearsal").count(), 2);
        assert!(
            !upcoming_module(&weeks, today, 1)
                .to_html()
                .contains("Rehearsal")
        );

        let midnight = Local.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap();
        let rolled_today = today_module(&weeks, &midnight, true).to_html();
        assert!(rolled_today.contains("School book fair"));
        assert!(!rolled_today.contains("Music lesson"));
        let rolled_upcoming = upcoming_module(&weeks, midnight.date_naive(), 1).to_html();
        assert!(rolled_upcoming.contains("Tomorrow") && rolled_upcoming.contains("Rehearsal"));
        assert!(!rolled_upcoming.contains("School book fair"));
    }

    #[test]
    fn elapsed_and_chronological_order_use_instants_when_the_clock_repeats() {
        let local = |time: &str| {
            time.parse::<DateTime<Utc>>()
                .unwrap()
                .with_timezone(&New_York)
        };
        let at = |title, start: &str, end: &str| {
            let start = local(start);
            let date = start.date_naive();
            let mut event = Event::feed_on(title, Some(start.time()), date, date, date);
            event.timing = Some(EventTiming {
                start: start.to_utc(),
                end: local(end).to_utc(),
            });
            event
        };
        let events = [
            at("Second", "2026-11-01T06:10:00Z", "2026-11-01T06:30:00Z"),
            at("First", "2026-11-01T05:45:00Z", "2026-11-01T06:05:00Z"),
        ];
        let (before, _) = today_rows(&events, &local("2026-11-01T05:50:00Z"), true);
        assert_eq!(before[0].event.title, "First");
        assert!(!before[0].elapsed);
        let (after, _) = today_rows(&events, &local("2026-11-01T06:06:00Z"), false);
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].event.title, "Second");
    }

    #[test]
    fn busy_agenda_reports_events_beyond_the_rendering_budget() {
        let now = Local.with_ymd_and_hms(2026, 11, 30, 12, 0, 0).unwrap();
        let weeks = rolling_weeks(now.date_naive(), |date| {
            (0..100)
                .rev()
                .map(|index| Event::feed_on(&format!("Item {index:03}"), None, date, date, date))
                .collect()
        });
        let html = today_module(&weeks, &now, true).to_html();
        assert_eq!(html.matches("data-agenda-row").count(), MAX_ROWS);
        assert!(html.contains("Item 000") && !html.contains("Item 080"));
        assert!(html.contains("+20 more"));

        let html = upcoming_module(&weeks, now.date_naive(), 7).to_html();
        assert_eq!(html.matches("data-agenda-row").count(), MAX_ROWS);
        assert!(html.contains("+620 more"));
    }
}
