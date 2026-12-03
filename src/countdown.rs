use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    num::NonZeroU32,
};

use chrono::{DateTime, Days, NaiveDate, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};

use crate::{
    calendar::{EventId, Occurrence, Stamp},
    feed::{Snapshot, Source, SourceId},
};

pub const DISPLAY_LIMIT: usize = 3;
pub const NAME_LIMIT: usize = 80;
pub const EMOJI_LIMIT: usize = 32;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Selection {
    pub source: SourceId,
    pub event: EventId,
    pub every_occurrence: bool,
}

impl Selection {
    pub fn new(source: &SourceId, mut event: EventId, every_occurrence: bool) -> Self {
        if every_occurrence {
            event.occurrence = None;
        }
        Self {
            source: source.clone(),
            event,
            every_occurrence,
        }
    }

    pub fn matches(&self, id: &EventId) -> bool {
        self.event.uid == id.uid
            && if self.every_occurrence {
                id.occurrence.is_some()
            } else {
                self.event.occurrence == id.occurrence
            }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct Presentation {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<NonZeroU32>,
}

impl Presentation {
    pub fn parse(name: &str, emoji: &str, order: &str) -> Result<Self, &'static str> {
        fn optional_text(value: &str, limit: usize) -> Option<Option<String>> {
            let value = value.trim();
            (value.chars().count() <= limit && !value.chars().any(char::is_control))
                .then(|| (!value.is_empty()).then(|| value.to_owned()))
        }

        let order = match order.trim() {
            "" => None,
            value => Some(
                value
                    .parse()
                    .map_err(|_| "Enter a positive whole number for the display order.")?,
            ),
        };
        Ok(Self {
            display_name: optional_text(name, NAME_LIMIT)
                .ok_or("Enter a display name of up to 80 characters on one line.")?,
            emoji: optional_text(emoji, EMOJI_LIMIT).ok_or("Enter a single emoji.")?,
            order,
        })
    }

    pub fn title<'a>(&'a self, event_title: &'a str) -> &'a str {
        self.display_name.as_deref().unwrap_or(event_title)
    }

    pub fn order_key(&self) -> (bool, Option<NonZeroU32>) {
        (self.order.is_none(), self.order)
    }
}

pub type Selections = BTreeMap<Selection, Presentation>;

pub struct Upcoming<'a> {
    pub event: &'a Occurrence,
    pub date: NaiveDate,
    pub time: Option<NaiveTime>,
}

impl<'a> Upcoming<'a> {
    pub fn at(event: &'a Occurrence, now: &DateTime<impl TimeZone>) -> Option<Self> {
        let (date, time) = event.start.in_zone(&now.timezone());
        if date < now.date_naive() {
            return None;
        }
        let passed = match event.start {
            Stamp::Date(_) => false,
            Stamp::Instant(start) => match event.end {
                Some(Stamp::Instant(end)) if end > start => now.to_utc() >= end,
                _ => now.to_utc() > start,
            },
        };
        (!passed).then_some(Self { event, date, time })
    }

    pub fn sort_key(&self) -> (NaiveDate, Option<NaiveTime>, Stamp, &Option<EventId>) {
        (self.date, self.time, self.event.start, &self.event.id)
    }

    pub fn remaining(&self, today: NaiveDate) -> Remaining {
        match (self.date - today).num_days() {
            days @ 2.. => Remaining::Days(days),
            1 => Remaining::Tomorrow,
            _ => Remaining::Today,
        }
    }
}

#[derive(Clone, Copy)]
pub enum Remaining {
    Days(i64),
    Tomorrow,
    Today,
}

impl fmt::Display for Remaining {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Days(days) => write!(out, "{days} days"),
            Self::Tomorrow => out.write_str("Tomorrow"),
            Self::Today => out.write_str("Today!"),
        }
    }
}

pub fn resolve<'a>(
    selection: &Selection,
    source: &'a Source,
    now: &DateTime<impl TimeZone>,
) -> Option<Upcoming<'a>> {
    if source.id != selection.source {
        return None;
    }
    let Snapshot::Loaded { data, .. } = &source.snapshot else {
        return None;
    };
    data.occurrences
        .iter()
        .filter(|event| event.id.as_ref().is_some_and(|id| selection.matches(id)))
        .filter_map(|event| Upcoming::at(event, now))
        .min_by(|a, b| a.sort_key().cmp(&b.sort_key()))
}

pub struct DisplayCountdown<'a> {
    pub source: &'a SourceId,
    pub upcoming: Upcoming<'a>,
    pub presentation: &'a Presentation,
}

pub fn for_display<'a>(
    selections: &'a Selections,
    sources: &'a [Source],
    now: &DateTime<impl TimeZone>,
) -> Vec<DisplayCountdown<'a>> {
    let mut events: Vec<_> = selections
        .iter()
        .filter_map(|(selection, presentation)| {
            let source = sources
                .iter()
                .find(|source| source.id == selection.source)?;
            Some((
                selection,
                DisplayCountdown {
                    source: &source.id,
                    upcoming: resolve(selection, source, now)?,
                    presentation,
                },
            ))
        })
        .collect();
    events.sort_by(|(selection_a, a), (selection_b, b)| {
        a.presentation
            .order_key()
            .cmp(&b.presentation.order_key())
            .then_with(|| a.upcoming.sort_key().cmp(&b.upcoming.sort_key()))
            .then_with(|| selection_a.cmp(selection_b))
    });
    let mut seen = BTreeSet::new();
    events
        .into_iter()
        .filter_map(|(selection, item)| {
            seen.insert((&selection.source, &item.upcoming.event.id))
                .then_some(item)
        })
        .take(DISPLAY_LIMIT)
        .collect()
}

pub fn discovery_end(today: NaiveDate) -> NaiveDate {
    today + Days::new(crate::calendar::DISCOVERY_DAYS)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::{TimeDelta, TimeZone};
    use chrono_tz::{America::New_York, Tz};

    use super::*;
    use crate::{calendar::OccurrenceId, ics};

    fn date(value: &str) -> NaiveDate {
        value.parse().unwrap()
    }

    fn local(value: &str) -> DateTime<Tz> {
        New_York
            .from_local_datetime(&value.parse().unwrap())
            .single()
            .unwrap()
    }

    fn feed(id: &str, events: &str) -> Source {
        let content = format!("BEGIN:VCALENDAR\nVERSION:2.0\n{events}END:VCALENDAR\n");
        let data = ics::parse(content.as_bytes(), date("2026-10-25"), date("2026-11-22")).unwrap();
        Source {
            id: SourceId::Ics(id.to_owned()),
            label: None,
            fallback_name: None,
            custom_color: None,
            snapshot: Snapshot::loaded(Arc::new(data)),
        }
    }

    fn all_day(uid: &str, date: &str, title: &str) -> String {
        format!("BEGIN:VEVENT\nUID:{uid}\nDTSTART;VALUE=DATE:{date}\nSUMMARY:{title}\nEND:VEVENT\n")
    }

    fn selection(source: &Source, uid: &str) -> Selection {
        Selection::new(
            &source.id,
            EventId {
                uid: uid.to_owned(),
                occurrence: None,
            },
            false,
        )
    }

    fn configured<const N: usize>(selections: [Selection; N]) -> Selections {
        selections
            .into_iter()
            .map(|selection| (selection, Presentation::default()))
            .collect()
    }

    #[test]
    fn one_time_event_counts_days_today_and_expires() {
        let source = feed("family", &all_day("break", "20261028", "School break"));
        let selection = selection(&source, "break");
        for (time, expected) in [
            ("2026-10-25T08:00:00", "3 days"),
            ("2026-10-27T23:59:00", "Tomorrow"),
            ("2026-10-28T23:59:00", "Today!"),
        ] {
            let now = local(time);
            assert_eq!(
                resolve(&selection, &source, &now)
                    .unwrap()
                    .remaining(now.date_naive())
                    .to_string(),
                expected
            );
        }
        assert!(resolve(&selection, &source, &local("2026-10-29T00:00:00")).is_none());
    }

    #[test]
    fn renamed_and_rescheduled_events_follow_the_source_beyond_the_grid() {
        let first = feed("family", &all_day("break", "20261201", "School break"));
        let changed = feed("family", &all_day("break", "20281101", "Winter trip"));
        let selection = selection(&first, "break");
        let now = local("2026-10-25T08:00:00");
        assert_eq!(
            resolve(&selection, &first, &now).unwrap().date,
            date("2026-12-01")
        );
        let item = resolve(&selection, &changed, &now).unwrap();
        assert_eq!(item.event.title, "Winter trip");
        assert_eq!(item.date, date("2028-11-01"));
        let Snapshot::Loaded { data, .. } = changed.snapshot else {
            panic!()
        };
        assert!(data.events.is_empty());
    }

    const CLUB: &str = "BEGIN:VEVENT
UID:club
DTSTART;VALUE=DATE:20261027
RRULE:FREQ=WEEKLY;COUNT=5
EXDATE;VALUE=DATE:20261103
SUMMARY:Book club
END:VEVENT
BEGIN:VEVENT
UID:club
RECURRENCE-ID;VALUE=DATE:20261110
DTSTART;VALUE=DATE:20261208
SUMMARY:Moved book club
END:VEVENT
BEGIN:VEVENT
UID:club
RECURRENCE-ID;VALUE=DATE:20261117
STATUS:CANCELLED
END:VEVENT
";

    #[test]
    fn recurring_series_advances_using_exclusions_cancellations_and_moves() {
        let source = feed("family", CLUB);
        let id = EventId {
            uid: "club".into(),
            occurrence: Some(OccurrenceId::Ics(Stamp::Date(date("2026-10-27")))),
        };
        let series = Selection::new(&source.id, id, true);
        for (time, expected) in [
            ("2026-10-26T08:00:00", "2026-10-27"),
            ("2026-10-28T08:00:00", "2026-11-24"),
            ("2026-11-25T08:00:00", "2026-12-08"),
        ] {
            assert_eq!(
                resolve(&series, &source, &local(time)).unwrap().date,
                date(expected)
            );
        }
        assert!(resolve(&series, &source, &local("2026-12-09T08:00:00")).is_none());
    }

    #[test]
    fn individual_occurrence_follows_its_original_recurrence_id_and_never_advances() {
        let source = feed("family", CLUB);
        let original = date("2026-11-10");
        let selection = Selection::new(
            &source.id,
            EventId {
                uid: "club".into(),
                occurrence: Some(OccurrenceId::Ics(Stamp::Date(original))),
            },
            false,
        );
        let item = resolve(&selection, &source, &local("2026-10-26T08:00:00")).unwrap();
        assert_eq!(item.event.title, "Moved book club");
        assert_eq!(item.date, date("2026-12-08"));
        assert!(resolve(&selection, &source, &local("2026-12-09T08:00:00")).is_none());

        let first = Selection::new(
            &source.id,
            EventId {
                uid: "club".into(),
                occurrence: Some(OccurrenceId::Ics(Stamp::Date(date("2026-10-27")))),
            },
            false,
        );
        let now = local("2026-10-28T08:00:00");
        assert!(resolve(&first, &source, &now).is_none());
        assert!(
            resolve(
                &Selection::new(&source.id, first.event, true),
                &source,
                &now
            )
            .is_some()
        );
    }

    #[test]
    fn sparse_recurrence_continues_beyond_discovery() {
        let source = feed(
            "family",
            "BEGIN:VEVENT\nUID:reunion\nDTSTART;VALUE=DATE:20261028\nRRULE:FREQ=YEARLY;INTERVAL=3;COUNT=2\nEND:VEVENT\n",
        );
        let series = Selection::new(
            &source.id,
            EventId {
                uid: "reunion".into(),
                occurrence: None,
            },
            true,
        );
        assert_eq!(
            resolve(&series, &source, &local("2026-10-29T08:00:00"))
                .unwrap()
                .date,
            date("2029-10-28")
        );
    }

    #[test]
    fn cancellations_and_successful_removals_clear_countdowns_but_offline_cache_survives() {
        let event = all_day("break", "20261028", "School break");
        let source = feed("family", &event);
        let selection = selection(&source, "break");
        let now = local("2026-10-25T08:00:00");
        let mut stale = source;
        let Snapshot::Loaded {
            problem: status, ..
        } = &mut stale.snapshot
        else {
            panic!()
        };
        *status = Some("temporary outage".into());

        assert!(resolve(&selection, &stale, &now).is_some());
        assert!(resolve(&selection, &stale, &local("2026-10-29T08:00:00")).is_none());
        let cancelled = event.replace("END:VEVENT", "STATUS:CANCELLED\nEND:VEVENT");
        assert!(resolve(&selection, &feed("family", &cancelled), &now).is_none());
        assert!(resolve(&selection, &feed("family", ""), &now).is_none());
        assert!(for_display(&configured([selection]), &[], &now).is_empty());
    }

    #[test]
    fn identical_ics_uids_are_scoped_to_the_calendar() {
        let family = feed("family", &all_day("shared", "20261028", "Family event"));
        let other = feed("other", &all_day("shared", "20261029", "Other event"));
        let selection = selection(&family, "shared");
        let now = local("2026-10-25T08:00:00");
        assert!(resolve(&selection, &other, &now).is_none());
        let sources = [other, family];
        let selections = configured([selection]);
        let active = for_display(&selections, &sources, &now);
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].upcoming.event.title, "Family event");
    }

    fn timed(start: DateTime<Tz>, end: DateTime<Tz>) -> Occurrence {
        Occurrence {
            untitled: false,
            id: None,
            title: "Timed event".into(),
            start: Stamp::Instant(start.to_utc()),
            end: Some(Stamp::Instant(end.to_utc())),
            color: None,
        }
    }

    #[test]
    fn dst_uses_civil_day_distance_and_timed_end() {
        for (now, start, end, hours) in [
            (
                "2026-03-07T10:00:00",
                "2026-03-08T10:00:00",
                "2026-03-08T11:00:00",
                23,
            ),
            (
                "2026-10-31T10:00:00",
                "2026-11-01T10:00:00",
                "2026-11-01T11:00:00",
                25,
            ),
        ] {
            let (now, start, end) = (local(now), local(start), local(end));
            assert_eq!((start - now).num_hours(), hours);
            let event = timed(start, end);
            assert_eq!(
                Upcoming::at(&event, &now)
                    .unwrap()
                    .remaining(now.date_naive())
                    .to_string(),
                "Tomorrow"
            );
            let ongoing = start + TimeDelta::minutes(30);
            assert_eq!(
                Upcoming::at(&event, &ongoing)
                    .unwrap()
                    .remaining(ongoing.date_naive())
                    .to_string(),
                "Today!"
            );
            assert!(Upcoming::at(&event, &end).is_none());
        }
    }

    #[test]
    fn all_day_events_keep_civil_dates_while_timed_events_convert_from_utc() {
        let source = feed(
            "family",
            "BEGIN:VEVENT\nUID:break\nDTSTART;VALUE=DATE:20261026\nDTEND;VALUE=DATE:20261028\nEND:VEVENT\nBEGIN:VEVENT\nUID:timed\nDTSTART:20261026T035500Z\nEND:VEVENT\n",
        );
        let all_day = selection(&source, "break");
        let timed_selection = selection(&source, "timed");
        let before_midnight = local("2026-10-25T23:50:00");
        let first = resolve(&all_day, &source, &before_midnight).unwrap();
        assert_eq!(
            first.remaining(before_midnight.date_naive()).to_string(),
            "Tomorrow"
        );
        assert_eq!(first.date, date("2026-10-26"));
        let second = resolve(&timed_selection, &source, &before_midnight).unwrap();
        assert_eq!(
            second.remaining(before_midnight.date_naive()).to_string(),
            "Today!"
        );
        assert_eq!(second.date, date("2026-10-25"));

        let start_day = local("2026-10-26T15:00:00");
        assert_eq!(
            resolve(&all_day, &source, &start_day)
                .unwrap()
                .remaining(start_day.date_naive())
                .to_string(),
            "Today!"
        );
        assert!(resolve(&all_day, &source, &local("2026-10-27T00:00:00")).is_none());

        let overnight = timed(local("2026-10-26T23:00:00"), local("2026-10-27T01:00:00"));
        assert!(Upcoming::at(&overnight, &local("2026-10-26T23:59:00")).is_some());
        assert!(Upcoming::at(&overnight, &local("2026-10-27T00:00:00")).is_none());
    }

    #[test]
    fn display_shows_the_first_three_uses_stable_ties_and_deduplicates() {
        let mut events = CLUB.to_owned();
        for (uid, day) in [("a", "30"), ("b", "30"), ("c", "30")] {
            events.push_str(&all_day(uid, &format!("202610{day}"), uid));
        }
        let source = feed("family", &events);
        let id = EventId {
            uid: "club".into(),
            occurrence: Some(OccurrenceId::Ics(Stamp::Date(date("2026-10-27")))),
        };
        let priority = selection(&source, "c");
        let recurring = Selection::new(&source.id, id.clone(), true);
        let mut selections = configured([
            recurring.clone(),
            Selection::new(&source.id, id, false),
            priority.clone(),
            selection(&source, "b"),
            selection(&source, "a"),
        ]);
        let sources = [source];
        let titles = |selections: &Selections| {
            for_display(selections, &sources, &local("2026-10-25T08:00:00"))
                .into_iter()
                .map(|item| {
                    item.presentation
                        .title(&item.upcoming.event.title)
                        .to_owned()
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(titles(&selections), ["Book club", "a", "b"]);
        selections.insert(
            recurring,
            Presentation::parse("Book club series", "", "1").unwrap(),
        );
        selections.insert(priority, Presentation::parse("", "", "2").unwrap());
        assert_eq!(titles(&selections), ["Book club series", "c", "a"]);
    }
}
