pub mod api;
pub mod oauth;
pub mod setup;

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Days, Local, NaiveDate, TimeZone, Utc};
use reqwest::StatusCode;

pub use crate::calendar::hex_color as hex;

use crate::{
    calendar::{CalendarData, EventColor, EventId, Occurrence, OccurrenceId},
    countdown::{self, Selection, Upcoming},
};

pub async fn load(
    google: &api::Google,
    id: &str,
    from: NaiveDate,
    until: NaiveDate,
    selections: &[Selection],
) -> Result<CalendarData, api::Error> {
    let now = Local::now();
    let horizon = countdown::discovery_end(now.date_naive());
    // All-day results are filtered by Google in the source calendar's timezone.
    let min = utc_midnight(from - Days::new(1));
    let max = utc_midnight(horizon + Days::new(1));
    let (calendar, events, palette, label_events, labels) = tokio::join!(
        google.calendar(id),
        google.events(id, min, max),
        google.colors(),
        google.event_labels(id, min, utc_midnight(until + Days::new(1))),
        google.labels(id),
    );
    let calendar = calendar?;
    let palette = palette.ok();
    let labels: HashMap<_, _> = labels
        .ok()
        .flatten()
        .unwrap_or_default()
        .into_iter()
        .map(|label| (label.id, label.background_color))
        .collect();
    let label_events: HashMap<_, _> = label_events
        .unwrap_or_default()
        .into_iter()
        .filter_map(|event| Some((event.id, event.event_label_id?)))
        .collect();
    let default_color = calendar_color(&calendar, palette.as_ref());
    let zone = calendar.time_zone.as_deref();
    let mut by_id = BTreeMap::new();
    for event in events? {
        let label = label_events
            .get(&event.id)
            .and_then(|id| labels.get(id))
            .and_then(|color| hex(color));
        if let Some(occurrence) = normalize(&event, zone, label, palette.as_ref()) {
            by_id.insert(event.id, occurrence);
        }
    }

    // A missing selection can have moved beyond the browse window. Ask Google
    // for the event by ID or for future instances of its recurring master.
    for selection in selections {
        if by_id.values().any(|event| {
            event.id.as_ref().is_some_and(|id| selection.matches(id))
                && (!selection.every_occurrence || Upcoming::at(event, &now).is_some())
        }) {
            continue;
        }
        let result = if selection.every_occurrence {
            google
                .instances(
                    id,
                    &selection.event.uid,
                    max - chrono::TimeDelta::days(2),
                    utc_midnight(horizon + Days::new(3650)),
                )
                .await
        } else {
            let event_id = match &selection.event.occurrence {
                Some(OccurrenceId::Google(id)) => id,
                None => &selection.event.uid,
                _ => continue,
            };
            google.event(id, event_id).await.map(|event| vec![event])
        };
        let events = match result {
            Ok(events) => events,
            Err(api::Error::Status(StatusCode::NOT_FOUND | StatusCode::GONE)) => continue,
            Err(error) => return Err(error),
        };
        for event in events {
            if let Some(occurrence) = normalize(&event, zone, None, palette.as_ref()) {
                by_id.entry(event.id).or_insert(occurrence);
            }
        }
    }

    let mut data = CalendarData {
        name: Some(calendar.summary),
        default_color: default_color.map(|accent| EventColor {
            accent,
            detail: "Google calendar color".into(),
        }),
        ..CalendarData::default()
    };
    for event in by_id.into_values() {
        data.add(event, from, until);
    }
    data.sort_days();
    Ok(data)
}

fn utc_midnight(date: NaiveDate) -> DateTime<Utc> {
    Utc.from_utc_datetime(&date.and_hms_opt(0, 0, 0).unwrap())
}

fn normalize(
    event: &api::GoogleEvent,
    zone: Option<&str>,
    label: Option<String>,
    palette: Option<&api::Palette>,
) -> Option<Occurrence> {
    if event.cancelled() {
        return None;
    }
    let start = event.start.as_ref()?.stamp(zone)?;
    let end = event
        .end
        .as_ref()
        .filter(|_| !event.end_time_unspecified)
        .and_then(|end| end.stamp(zone));
    let id = match &event.recurring_event_id {
        Some(series) => EventId {
            uid: series.clone(),
            occurrence: Some(OccurrenceId::Google(event.id.clone())),
        },
        None => EventId {
            uid: event.id.clone(),
            occurrence: None,
        },
    };
    let legacy = || {
        let color = palette?.event.get(event.color_id.as_deref()?)?;
        Some(EventColor {
            accent: hex(&color.background)?,
            detail: "Google event color".into(),
        })
    };
    let color = label
        .map(|accent| EventColor {
            accent,
            detail: "Google event label".into(),
        })
        .or_else(legacy);
    Some(Occurrence {
        id: Some(id),
        title: event.title().to_owned(),
        untitled: event.summary.is_none(),
        start,
        end,
        color,
    })
}

pub fn calendar_color(calendar: &api::Calendar, palette: Option<&api::Palette>) -> Option<String> {
    calendar
        .background_color
        .as_deref()
        .and_then(hex)
        .or_else(|| {
            hex(&palette?
                .calendar
                .get(calendar.color_id.as_deref()?)?
                .background)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::Stamp;

    #[test]
    fn google_instances_use_google_ids_and_ignore_cancellations() {
        let row = |id, day, title| -> api::GoogleEvent {
            serde_json::from_value(serde_json::json!({
                "id": id, "iCalUID": "shared", "recurringEventId": "master",
                "originalStartTime": {"date": "2026-12-01"},
                "start": {"date": day}, "summary": title
            }))
            .unwrap()
        };
        let first = normalize(&row("instance-1", "2026-12-01", "Club"), None, None, None).unwrap();
        let changed =
            normalize(&row("instance-1", "2028-12-01", "Moved"), None, None, None).unwrap();
        let next = normalize(&row("instance-2", "2026-12-08", "Club"), None, None, None).unwrap();
        assert_eq!(first.id, changed.id);
        assert_ne!(first.start, changed.start);
        assert_eq!(changed.title, "Moved");
        assert_ne!(first.id, next.id);
        assert_eq!(changed.id.unwrap().uid, "master");
        assert_eq!(next.start, Stamp::Date("2026-12-08".parse().unwrap()));

        let cancelled = serde_json::from_str(
            r#"{"id":"instance-1","recurringEventId":"master","status":"cancelled"}"#,
        )
        .unwrap();
        assert!(normalize(&cancelled, None, None, None).is_none());
    }
}
