mod compare;
mod overlay;

pub use overlay::{SessionColors, start_session};

use std::{
    collections::{BTreeMap, HashMap},
    net::Ipv4Addr,
};

use axum::{Router, http::header::CACHE_CONTROL, response::Html, routing::get};
use chrono::{DateTime, Days, Local, NaiveDate, NaiveTime};
use leptos::prelude::RenderHtml;

use crate::{
    app::{self, DayColors},
    calendar::{self, Event, EventColor, Stamp},
    google::{api, calendar_color, hex},
    settings::Config,
};

struct Window {
    from: NaiveDate,
    until: NaiveDate,
    min: DateTime<Local>,
    max: DateTime<Local>,
}

impl Window {
    fn at(today: NaiveDate) -> Option<Self> {
        let from = calendar::week_start(today);
        let until = from + Days::new(calendar::WINDOW_DAYS);
        let midnight = |date: NaiveDate| {
            date.and_time(NaiveTime::MIN)
                .and_local_timezone(Local)
                .earliest()
        };
        Some(Self {
            from,
            until,
            min: midnight(from)?,
            max: midnight(until)?,
        })
    }

    fn includes(&self, event: &Occurrence) -> bool {
        let (first, last) = event.days();
        first < self.until && last >= self.from
    }
}

struct Occurrence {
    ids: Vec<String>,
    title: String,
    start: Stamp,
    original: Option<Stamp>,
    end: Option<Stamp>,
}

impl Occurrence {
    fn days(&self) -> (NaiveDate, NaiveDate) {
        let (first, _) = self.start.local();
        let last = self.start.last_day(self.end);
        (first, last)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Label,
    Legacy,
    Calendar,
    Fallback,
}

impl Source {
    fn description(self) -> &'static str {
        match self {
            Self::Label => "Google event label",
            Self::Legacy => "Google event colorId",
            Self::Calendar => "Google calendar default",
            Self::Fallback => "RustyWall fallback",
        }
    }

    fn explicit(self) -> bool {
        matches!(self, Self::Label | Self::Legacy)
    }
}

struct Resolved {
    accent: String,
    source: Source,
}

struct GoogleRow {
    number: usize,
    occurrence: Occurrence,
    color: Resolved,
    legacy_id: Option<String>,
    label_id: Option<String>,
    unknown_label: bool,
    unknown_legacy: bool,
}

impl GoogleRow {
    fn explicit(&self) -> bool {
        self.legacy_id.is_some() || self.label_id.is_some()
    }

    fn event_color(&self) -> EventColor {
        let legacy_id = self.legacy_id.as_deref().filter(|id| {
            self.color.source == Source::Legacy && id.bytes().all(|byte| byte.is_ascii_digit())
        });
        let source = self.color.source.description();
        let color_name = match legacy_id {
            Some(id) => format!("{source} {id}"),
            None => source.to_owned(),
        };
        EventColor {
            accent: self.color.accent.clone(),
            detail: format!(
                "Google row #{} · {color_name} · {}",
                self.number, self.color.accent
            ),
        }
    }
}

pub async fn run(preview: bool, config: &Config) -> Result<(), String> {
    let (now, window, rows) = fetch_google(&config.google).await?;
    let comparison = compare::run(
        &rows,
        &window,
        config.ics.first().map(|feed| feed.url.as_str()),
    )
    .await;
    if preview && rows.iter().any(|row| row.color.source.explicit()) {
        if let Err(error) = &comparison {
            eprintln!("{error}");
        }
        return serve_preview(rows, &window, now, config.appearance()).await;
    } else if preview {
        println!("Preview omitted because no explicit event colors could be resolved.");
    }
    comparison.map(|_| ())
}

async fn fetch_google(
    settings: &crate::settings::Google,
) -> Result<(DateTime<Local>, Window, Vec<GoogleRow>), String> {
    let google = api::Google::configured(settings)
        .map_err(|error| error.to_string())?
        .ok_or("Connect Google in Settings or set GOOGLE_ACCESS_TOKEN.")?;
    let calendars = google
        .calendars()
        .await
        .map_err(|error| format!("Google calendarList failed ({error})."))?;
    println!("Google authentication accepted.");
    let mut matches = calendars
        .into_iter()
        .filter(|calendar| calendar.summary == "Family");
    let calendar = matches
        .next()
        .ok_or("No calendar has the exact summary Family.")?;
    if matches.next().is_some() {
        return Err(
            "Multiple calendars have the exact summary Family. No calendar was selected.".into(),
        );
    }
    println!(
        "Family calendar found. Primary: {}. Access: {}.",
        calendar.primary,
        access_role(calendar.access_role.as_deref())
    );

    let now = Local::now();
    let window =
        Window::at(now.date_naive()).ok_or("Could not determine local calendar boundaries.")?;
    println!(
        "Window: {} through {} (exclusive end).",
        window.from, window.until
    );
    let (events, colors, label_events, labels) = tokio::join!(
        google.events(&calendar.id, window.min.to_utc(), window.max.to_utc()),
        google.colors(),
        google.event_labels(&calendar.id, window.min.to_utc(), window.max.to_utc()),
        google.labels(&calendar.id),
    );
    let mut events = events.map_err(|error| format!("Google events.list failed ({error})."))?;
    let colors = colors.map_err(|error| format!("Google colors.get failed ({error})."))?;
    match label_events {
        Ok(label_events) => {
            let by_id: HashMap<_, _> = label_events
                .into_iter()
                .map(|event| (event.id, event.event_label_id))
                .collect();
            let mut joined = 0;
            for event in &mut events {
                if let Some(label) = by_id.get(&event.id) {
                    joined += 1;
                    event.event_label_id = label.clone();
                }
            }
            println!(
                "Google label-mode results matched {} of {} event IDs.",
                joined,
                events.len()
            );
        }
        Err(error) => println!(
            "Google label-mode read unavailable ({error}). Legacy colors will still be tested."
        ),
    }
    let labels: HashMap<_, _> = match labels {
        Ok(Some(labels)) => {
            println!(
                "Google calendar exposed {} label definitions.",
                labels.len()
            );
            labels
                .into_iter()
                .map(|label| (label.id, label.background_color))
                .collect()
        }
        Ok(None) => {
            println!("Google calendar returned no label palette.");
            HashMap::new()
        }
        Err(error) => {
            println!("Google calendar label palette unavailable ({error}).");
            HashMap::new()
        }
    };
    drop(google);

    report_palette(&calendar, &colors);
    let rows = report_google(&events, &calendar, &colors, &labels, &window);
    Ok((now, window, rows))
}

fn access_role(role: Option<&str>) -> &'static str {
    match role {
        Some("owner") => "owner",
        Some("writer") => "writer",
        Some("writerWithoutPrivateAccess") => "writerWithoutPrivateAccess",
        Some("reader") => "reader",
        Some("freeBusyReader") => "freeBusyReader",
        _ => "unknown",
    }
}

fn report_palette(calendar: &api::Calendar, palette: &api::Palette) {
    let show = |raw: Option<&str>| {
        raw.and_then(hex)
            .unwrap_or_else(|| "absent or invalid".to_owned())
    };
    let mut calendar_id = calendar
        .color_id
        .as_deref()
        .filter(|value| value.bytes().all(|byte| byte.is_ascii_digit()));
    if calendar_id == Some("") {
        calendar_id = None;
    }
    let default = calendar_color(calendar, Some(palette));
    println!(
        "Family color metadata: colorId {}, backgroundColor {}, foregroundColor {}.",
        calendar_id.unwrap_or("absent or non-numeric"),
        show(calendar.background_color.as_deref()),
        show(calendar.foreground_color.as_deref())
    );
    if let Some(color) = calendar_id.and_then(|id| palette.calendar.get(id)) {
        println!(
            "Family palette entry: background {}, foreground {}.",
            show(Some(&color.background)),
            show(Some(&color.foreground))
        );
    }
    println!(
        "Resolved Family default: {}. Google palette: {} event colors and {} calendar colors.",
        default.as_deref().unwrap_or("RustyWall fallback"),
        palette.event.len(),
        palette.calendar.len()
    );
    if let Some(updated) = palette
        .updated
        .as_deref()
        .and_then(|time| DateTime::parse_from_rfc3339(time).ok())
    {
        println!("Google palette last updated: {}.", updated.to_utc());
    }
}

fn report_google(
    events: &[api::GoogleEvent],
    calendar: &api::Calendar,
    palette: &api::Palette,
    labels: &HashMap<String, String>,
    window: &Window,
) -> Vec<GoogleRow> {
    let zone = calendar.time_zone.as_deref();
    let default = calendar_color(calendar, Some(palette));
    let mut rows = Vec::new();
    let mut outside = 0;
    let mut no_start = Vec::new();
    let cancelled = events.iter().filter(|event| event.cancelled()).count();
    for (index, event) in events.iter().enumerate() {
        if event.cancelled() {
            continue;
        }
        let Some(start) = event.start.as_ref().and_then(|start| start.stamp(zone)) else {
            no_start.push(index + 1);
            continue;
        };
        let end = if event.end_time_unspecified {
            None
        } else {
            event.end.as_ref().and_then(|end| end.stamp(zone))
        };
        let original = event
            .original_start_time
            .as_ref()
            .and_then(|start| start.stamp(zone));
        let provider_id = event
            .recurring_event_id
            .as_ref()
            .unwrap_or(&event.id)
            .clone();
        let ids = event
            .ical_uid
            .iter()
            .cloned()
            .chain([provider_id])
            .collect();
        let occurrence = Occurrence {
            ids,
            title: event.title().to_owned(),
            start,
            original,
            end,
        };
        if !window.includes(&occurrence) {
            outside += 1; // Google filters all-day events in the calendar's time zone.
            continue;
        }
        let legacy_id = event.color_id.clone().filter(|id| !id.is_empty());
        let label_id = event.event_label_id.clone().filter(|id| !id.is_empty());
        let label = event
            .event_label_id
            .as_ref()
            .and_then(|id| labels.get(id))
            .and_then(|color| hex(color));
        let legacy = event
            .color_id
            .as_ref()
            .and_then(|id| palette.event.get(id))
            .and_then(|color| hex(&color.background));
        let unknown_label = label_id.is_some() && label.is_none();
        let unknown_legacy = legacy_id.is_some() && legacy.is_none();
        let color = resolve(label, legacy, default.as_deref());
        rows.push(GoogleRow {
            number: index + 1,
            occurrence,
            color,
            legacy_id,
            label_id,
            unknown_label,
            unknown_legacy,
        });
    }
    let recurring = events
        .iter()
        .filter(|event| {
            event.recurring_event_id.is_some()
                || event
                    .recurrence
                    .as_ref()
                    .is_some_and(|rules| !rules.is_empty())
        })
        .count();
    println!(
        "Google API events retrieved: {} ({} cancelled, {} with recurrence metadata).",
        events.len(),
        cancelled,
        recurring
    );
    println!(
        "Google occurrences in the local display window: {} ({} outside it).",
        rows.len(),
        outside
    );
    if !no_start.is_empty() {
        println!("Google rows without a comparable start: {no_start:?}.");
    }
    println!(
        "Explicit event-level color metadata: {} of {} (legacy colorId {}, eventLabelId {}).",
        rows.iter().filter(|row| row.explicit()).count(),
        rows.len(),
        rows.iter().filter(|row| row.legacy_id.is_some()).count(),
        rows.iter().filter(|row| row.label_id.is_some()).count()
    );
    for source in [
        Source::Label,
        Source::Legacy,
        Source::Calendar,
        Source::Fallback,
    ] {
        println!(
            "{}: {} resolved.",
            source.description(),
            rows.iter().filter(|row| row.color.source == source).count()
        );
    }
    println!(
        "Inherited the calendar default without an explicit color reference: {}.",
        rows.iter()
            .filter(|row| !row.explicit() && row.color.source == Source::Calendar)
            .count()
    );
    println!(
        "Unresolved color references: {} label IDs, {} legacy color IDs.",
        rows.iter().filter(|row| row.unknown_label).count(),
        rows.iter().filter(|row| row.unknown_legacy).count()
    );
    rows
}

fn resolve(label: Option<String>, legacy: Option<String>, default: Option<&str>) -> Resolved {
    let (accent, source) = if let Some(color) = label {
        (color, Source::Label)
    } else if let Some(color) = legacy {
        (color, Source::Legacy)
    } else if let Some(color) = default {
        (color.to_owned(), Source::Calendar)
    } else {
        ("#2886c6".to_owned(), Source::Fallback)
    };
    Resolved { accent, source }
}

async fn serve_preview(
    rows: Vec<GoogleRow>,
    window: &Window,
    now: DateTime<Local>,
    appearance: crate::appearance::Settings,
) -> Result<(), String> {
    let mut events: BTreeMap<NaiveDate, Vec<(Event, EventColor)>> = BTreeMap::new();
    for row in rows {
        let (first, last) = row.occurrence.days();
        let (_, time) = row.occurrence.start.local();
        let color = row.event_color();
        let mut date = first.max(window.from);
        while date <= last && date < window.until {
            events.entry(date).or_default().push((
                Event::feed_on(&row.occurrence.title, time, first, last, date),
                color.clone(),
            ));
            date = date + Days::new(1);
        }
    }
    let (mut by_day, mut colors): (BTreeMap<_, _>, DayColors) = (BTreeMap::new(), BTreeMap::new());
    for (date, mut row) in events {
        row.sort_by(|(left, _), (right, _)| {
            (
                left.start.is_some() || left.continues,
                left.start,
                &left.title,
            )
                .cmp(&(
                    right.start.is_some() || right.continues,
                    right.start,
                    &right.title,
                ))
        });
        let (events, accents): (Vec<_>, Vec<_>) = row.into_iter().unzip();
        by_day.insert(date, events);
        colors.insert(date, accents.into_iter().enumerate().collect());
    }
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 3030)).await
        .map_err(|error| format!("Could not start the development preview on port 3030 ({error}). Stop the regular server first."))?;
    let page =
        std::sync::Arc::new(app::google_preview(now, &by_day, &colors, appearance).to_html());
    let router = crate::with_static_assets(Router::new().route(
        "/",
        get(move || {
            let page = page.clone();
            async move { ([(CACHE_CONTROL, "no-store")], Html((*page).clone())) }
        }),
    ));
    println!(
        "Development-only Family color preview at http://127.0.0.1:3030. Stop it with Ctrl-C."
    );
    axum::serve(listener, router)
        .await
        .map_err(|_| "The development preview stopped with a server error.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn label_colors_supersede_legacy_and_defaults() {
        let color = resolve(hex("#11aa22"), hex("#0000aa"), Some("#114455"));
        assert_eq!(color.accent, "#11aa22");
        assert!(color.source == Source::Label);
        assert!(
            resolve(hex("#bad style"), hex("#0000AA"), Some("#114455")).source == Source::Legacy
        );
        assert!(resolve(None, None, Some("#114455")).source == Source::Calendar);
        assert!(resolve(None, None, None).source == Source::Fallback);
    }

    #[test]
    fn preview_uses_google_accent_in_the_existing_grid() {
        let now = Local.with_ymd_and_hms(2026, 11, 24, 9, 0, 0).unwrap();
        let date = now.date_naive();
        let events = BTreeMap::from([(
            date,
            vec![Event::feed_on(
                "Synthetic event",
                NaiveTime::from_hms_opt(14, 0, 0),
                date,
                date,
                date,
            )],
        )]);
        let colors = BTreeMap::from([(
            date,
            BTreeMap::from([(
                0,
                EventColor {
                    accent: "#beaf22".to_owned(),
                    detail: "Google event label · #beaf22".to_owned(),
                },
            )]),
        )]);
        let html = app::google_preview(
            now,
            &events,
            &colors,
            crate::appearance::Settings::default(),
        )
        .to_html();
        assert!(html.contains("Google color preview · Family"));
        assert!(html.contains("--event-color:#beaf22"));
        assert!(html.contains("Google event label · #beaf22"));
        assert!(html.contains(r#"class="event-title">Synthetic event"#));
        assert_eq!(html.matches(r#"class="week""#).count(), 4);
        assert!(!html.contains(r#"http-equiv="refresh""#));
    }
}
