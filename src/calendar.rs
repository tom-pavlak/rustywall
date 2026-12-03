use std::collections::BTreeMap;

use chrono::{
    DateTime, Datelike, Days, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, TimeZone, Utc,
    Weekday,
};
use serde::{Deserialize, Serialize};

pub const DAYS_PER_WEEK: usize = 7;
const MAX_WEEKS: usize = 4;
pub const WINDOW_DAYS: u64 = (DAYS_PER_WEEK * MAX_WEEKS) as u64;
pub const DISCOVERY_DAYS: u64 = 400;
pub const DEFAULT_FEED_COLOR: &str = "#2886c6";

pub fn hex_color(raw: &str) -> Option<String> {
    let digits = raw.strip_prefix('#')?;
    (digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit()))
        .then(|| raw.to_ascii_lowercase())
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Stamp {
    Date(NaiveDate),
    Instant(DateTime<Utc>),
}

impl Stamp {
    pub fn local(self) -> (NaiveDate, Option<NaiveTime>) {
        self.in_zone(&Local)
    }

    pub fn in_zone(self, zone: &impl TimeZone) -> (NaiveDate, Option<NaiveTime>) {
        match self {
            Self::Date(date) => (date, None),
            Self::Instant(instant) => {
                let local = instant.with_timezone(zone);
                (local.date_naive(), Some(local.time()))
            }
        }
    }

    pub fn last_day(self, end: Option<Self>) -> NaiveDate {
        match (self, end) {
            (Self::Date(start), Some(Self::Date(end))) if end > start => end - Days::new(1),
            (Self::Instant(start), Some(Self::Instant(end))) if end > start => {
                Self::Instant(end - TimeDelta::nanoseconds(1)).local().0
            }
            _ => self.local().0,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OccurrenceId {
    Ics(Stamp),
    IcsFloating(NaiveDateTime),
    Google(String),
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EventId {
    pub uid: String,
    pub occurrence: Option<OccurrenceId>,
}

#[derive(Clone)]
pub struct Occurrence {
    pub id: Option<EventId>,
    pub title: String,
    pub untitled: bool,
    pub start: Stamp,
    pub end: Option<Stamp>,
    pub color: Option<EventColor>,
}

#[derive(Clone)]
pub struct EventColor {
    pub accent: String,
    pub detail: String,
}

#[derive(Default)]
pub struct CalendarData {
    pub name: Option<String>,
    pub default_color: Option<EventColor>,
    pub events: BTreeMap<NaiveDate, Vec<Event>>,
    pub occurrences: Vec<Occurrence>,
    pub issues: BTreeMap<&'static str, usize>,
}

impl CalendarData {
    pub fn add(&mut self, event: Occurrence, from: NaiveDate, until: NaiveDate) {
        let (first, start) = event.start.local();
        let last = event.start.last_day(event.end);
        if last < from {
            return;
        }
        let timing = match event.start {
            Stamp::Date(_) => None,
            Stamp::Instant(start) => Some(EventTiming {
                start,
                end: match event.end {
                    Some(Stamp::Instant(end)) if end > start => end,
                    _ => start,
                },
            }),
        };
        let mut day = first.max(from);
        while day < until && day <= last {
            let mut projected = Event::feed_on(&event.title, start, first, last, day);
            projected.untitled = event.untitled;
            projected.color = event.color.clone();
            projected.timing = timing;
            self.events.entry(day).or_default().push(projected);
            day = day + Days::new(1);
        }
        self.occurrences.push(event);
    }

    pub fn sort_days(&mut self) {
        for events in self.events.values_mut() {
            sort_events(events);
        }
    }

    pub fn issue_summary(&self) -> Option<String> {
        (!self.issues.is_empty()).then(|| {
            self.issues
                .iter()
                .map(|(issue, count)| format!("{issue} ({count})"))
                .collect::<Vec<_>>()
                .join(", ")
        })
    }
}

pub fn sort_events(events: &mut [Event]) {
    events.sort_by(|a, b| {
        (a.start.is_some() || a.continues, a.start, &a.title).cmp(&(
            b.start.is_some() || b.continues,
            b.start,
            &b.title,
        ))
    });
}

pub struct Day {
    pub date: NaiveDate,
    pub events: Vec<Event>,
}

pub type Week = [Day; DAYS_PER_WEEK];

pub fn week_start(date: NaiveDate) -> NaiveDate {
    date - Days::new(date.weekday().num_days_from_sunday().into())
}

pub fn rolling_weeks(
    today: NaiveDate,
    events_on: impl Fn(NaiveDate) -> Vec<Event>,
) -> [Week; MAX_WEEKS] {
    let sunday = week_start(today);
    std::array::from_fn(|week| {
        let start = sunday + Days::new((week * DAYS_PER_WEEK) as u64);
        std::array::from_fn(|day| {
            let date = start + Days::new(day as u64);
            Day {
                date,
                events: events_on(date),
            }
        })
    })
}

#[derive(Clone, Copy)]
pub enum Category {
    School,
    Activities,
    Family,
    Appointments,
    Feed,
}

impl Category {
    pub const ALL: [Self; 4] = [
        Self::School,
        Self::Activities,
        Self::Family,
        Self::Appointments,
    ];

    pub const fn class(self) -> &'static str {
        match self {
            Self::School => "school",
            Self::Activities => "activities",
            Self::Family => "family",
            Self::Appointments => "appointments",
            Self::Feed => "feed",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::School => "School",
            Self::Activities => "Activities",
            Self::Family => "Family",
            Self::Appointments => "Appointments",
            Self::Feed => "Calendar",
        }
    }
}

#[derive(Clone)]
pub struct Event {
    pub title: String,
    pub untitled: bool,
    pub display_name: Option<String>,
    pub start: Option<NaiveTime>,
    pub category: Category,
    pub continues: bool,
    pub span: Option<EventSpan>,
    pub color: Option<EventColor>,
    pub timing: Option<EventTiming>,
}

#[derive(Clone, Copy)]
pub struct EventTiming {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct EventSpan {
    pub first: NaiveDate,
    pub last: NaiveDate,
}

impl EventSpan {
    pub fn between(first: NaiveDate, last: NaiveDate) -> Option<Self> {
        (first < last).then_some(Self { first, last })
    }
}

impl Event {
    pub fn name(&self) -> &str {
        self.display_name.as_deref().unwrap_or(&self.title)
    }

    pub fn chronological_key(&self) -> (bool, Option<DateTime<Utc>>, Option<NaiveTime>, &str) {
        (
            self.start.is_some() || self.continues,
            self.timing.map(|timing| timing.start),
            self.start,
            &self.title,
        )
    }

    pub fn feed_on(
        title: &str,
        start: Option<NaiveTime>,
        first: NaiveDate,
        last: NaiveDate,
        date: NaiveDate,
    ) -> Self {
        Self {
            title: title.to_owned(),
            untitled: false,
            display_name: None,
            start: start.filter(|_| date == first),
            category: Category::Feed,
            continues: start.is_some() && date != first,
            span: EventSpan::between(first, last),
            color: None,
            timing: None,
        }
    }

    fn timed(hour: u32, minute: u32, title: &'static str, category: Category) -> Self {
        Self {
            title: title.to_owned(),
            untitled: false,
            display_name: None,
            start: NaiveTime::from_hms_opt(hour, minute, 0),
            category,
            continues: false,
            span: None,
            color: None,
            timing: None,
        }
    }

    fn all_day(title: &'static str, category: Category) -> Self {
        Self {
            title: title.to_owned(),
            untitled: false,
            display_name: None,
            start: None,
            category,
            continues: false,
            span: None,
            color: None,
            timing: None,
        }
    }
}

pub fn sample_events(date: NaiveDate) -> Vec<Event> {
    use Category::*;
    use Event as E;
    use Weekday::*;

    let cycle = week_start(date)
        .num_days_from_ce()
        .div_euclid(7)
        .rem_euclid(4);
    let mut events = match date.weekday() {
        Sun => vec![E::timed(17, 30, "Family dinner", Family)],
        Mon => vec![E::timed(16, 15, "Piano lesson", Activities)],
        Tue => vec![
            E::timed(8, 15, "School assembly", School),
            E::timed(17, 0, "Soccer practice", Activities),
        ],
        Wed => vec![E::timed(16, 0, "Library club", School)],
        Thu => vec![E::timed(17, 30, "Swim practice", Activities)],
        Fri => vec![E::timed(18, 30, "Pizza night", Family)],
        Sat => vec![E::timed(10, 0, "Soccer game", Activities)],
    };

    match (cycle, date.weekday()) {
        (0, Tue) => events.extend([
            E::all_day("Picture day", School),
            E::timed(15, 30, "Dentist", Appointments),
        ]),
        (0, Sat) => events.push(E::timed(14, 0, "Birthday party", Family)),
        (1, Mon) => events.push(E::all_day("Library books due", School)),
        (1, Thu) => events.push(E::timed(9, 30, "Eye exam", Appointments)),
        (2, Tue) => events.push(E::timed(15, 45, "Haircut", Appointments)),
        (2, Fri) => events.push(E::all_day("No school", School)),
        (3, Mon) => events.push(E::timed(9, 0, "Checkup", Appointments)),
        (3, Sat) => events.push(E::timed(15, 0, "Visit Grandma", Family)),
        _ => {}
    }

    if NaiveDate::from_ymd_opt(2026, 12, 8) == Some(date) {
        events.extend([
            E::timed(9, 30, "Book fair", School),
            E::timed(12, 15, "Class lunch", School),
            E::timed(18, 15, "Dinner with Grandma", Family),
            E::timed(19, 30, "Gift exchange", Family),
        ]);
    }

    events.sort_by_key(|event| event.start);
    events
}
