use std::{collections::BTreeMap, sync::Arc};

use chrono::{Days, NaiveDate, NaiveTime};
use tokio::sync::watch;

use crate::{
    app::DayColors,
    calendar::{Event, EventColor, EventSpan},
    feed::Snapshot,
};

use super::{Occurrence, Window, compare, fetch_google};

type Placement = (String, Option<NaiveTime>, bool, Option<EventSpan>);

#[derive(Default)]
pub struct Overlay {
    by_day: BTreeMap<NaiveDate, BTreeMap<Placement, Option<EventColor>>>,
}

impl Overlay {
    pub fn insert(&mut self, event: &Occurrence, color: Option<EventColor>, window: &Window) {
        let (first, last) = event.days();
        let (_, time) = event.start.local();
        let mut date = first.max(window.from);
        while date <= last && date < window.until {
            let key = (
                event.title.clone(),
                time.filter(|_| date == first),
                time.is_some() && date != first,
                EventSpan::between(first, last),
            );
            // A placement can represent two separate occurrences in the ICS display.
            self.by_day
                .entry(date)
                .or_default()
                .entry(key)
                .and_modify(|existing| *existing = None)
                .or_insert_with(|| color.clone());
            date = date + Days::new(1);
        }
    }

    fn colors_for(&self, days: &BTreeMap<NaiveDate, Vec<Event>>) -> DayColors {
        let mut result = BTreeMap::new();
        for (date, palette) in &self.by_day {
            let Some(events) = days.get(date) else {
                continue;
            };
            let mut counts = BTreeMap::new();
            let key = |event: &Event| {
                (
                    event.title.clone(),
                    event.start,
                    event.continues,
                    event.span,
                )
            };
            for event in events {
                *counts.entry(key(event)).or_insert(0) += 1;
            }
            let colors: BTreeMap<_, _> = events
                .iter()
                .enumerate()
                .filter_map(|(index, event)| {
                    let key = key(event);
                    if counts[&key] != 1 {
                        return None;
                    }
                    Some((index, palette.get(&key)?.as_ref()?.clone()))
                })
                .collect();
            if !colors.is_empty() {
                result.insert(*date, colors);
            }
        }
        result
    }

    fn color_count(&self) -> usize {
        self.by_day
            .values()
            .flat_map(|day| day.values())
            .flatten()
            .count()
    }
}

#[derive(Clone)]
pub struct SessionColors(watch::Receiver<Option<Arc<Overlay>>>);

impl SessionColors {
    pub fn for_calendar(&self, calendar: &Snapshot) -> Option<DayColors> {
        let Snapshot::Loaded { data, .. } = calendar else {
            return None;
        };
        let snapshot = self.0.borrow();
        let overlay = snapshot.as_ref()?;
        let colors = overlay.colors_for(&data.events);
        (!colors.is_empty()).then_some(colors)
    }
}

pub fn start_session(config: crate::settings::Config) -> SessionColors {
    let (sender, receiver) = watch::channel(None);
    tokio::spawn(async move {
        let load = async {
            let (_, window, rows) = fetch_google(&config.google).await?;
            compare::run(
                &rows,
                &window,
                config.ics.first().map(|feed| feed.url.as_str()),
            )
            .await
        };
        match load.await {
            Ok(overlay) if overlay.color_count() > 0 => {
                let count = overlay.color_count();
                sender.send_replace(Some(Arc::new(overlay)));
                println!(
                    "Temporary Google colors ready for {count} matched calendar placements. Reload the wall display to see them."
                );
            }
            Ok(_) => println!("No unambiguous Google color matches for this wall session."),
            Err(error) => eprintln!(
                "Temporary Google colors unavailable. {error} The wall display will use its regular colors."
            ),
        }
    });
    SessionColors(receiver)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::google_validation::Stamp;

    #[test]
    fn existing_feed_keeps_its_events_and_uses_only_unambiguous_colors() {
        let today: NaiveDate = "2026-11-24".parse().unwrap();
        let window = Window::at(today).unwrap();
        let occurrence = |name: &str| Occurrence {
            ids: Vec::new(),
            title: name.to_owned(),
            start: Stamp::Date(today),
            original: None,
            end: None,
        };
        let color = EventColor {
            accent: "#ad3222".to_owned(),
            detail: "Google event label".to_owned(),
        };
        let mut overlay = Overlay::default();
        overlay.insert(&occurrence("Colored"), Some(color.clone()), &window);
        overlay.insert(&occurrence("Duplicate"), Some(color.clone()), &window);
        overlay.insert(&occurrence("Duplicate"), None, &window);
        overlay.insert(&occurrence("Changed since snapshot"), Some(color), &window);
        let fixture = "BEGIN:VCALENDAR\nVERSION:2.0\n\
            BEGIN:VEVENT\nUID:1\nDTSTART;VALUE=DATE:20261124\nSUMMARY:Colored\nEND:VEVENT\n\
            BEGIN:VEVENT\nUID:2\nDTSTART;VALUE=DATE:20261124\nSUMMARY:Duplicate\nEND:VEVENT\n\
            BEGIN:VEVENT\nUID:3\nDTSTART;VALUE=DATE:20261124\nSUMMARY:Changed since snapshot\nEND:VEVENT\n\
            BEGIN:VEVENT\nUID:4\nDTSTART;VALUE=DATE:20261124\nSUMMARY:Changed since snapshot\nEND:VEVENT\n\
            BEGIN:VEVENT\nUID:5\nDTSTART;VALUE=DATE:20261124\nSUMMARY:New since snapshot\nEND:VEVENT\n\
            END:VCALENDAR\n";
        let data = crate::ics::parse(fixture.as_bytes(), window.from, window.until).unwrap();
        let events = &data.events[&today];
        let colors = overlay.colors_for(&data.events);
        assert_eq!(events.len(), 5);
        assert_eq!(colors[&today].len(), 1);
        let (&index, color) = colors[&today].first_key_value().unwrap();
        assert_eq!(events[index].title, "Colored");
        assert_eq!(color.accent, "#ad3222");
    }
}
