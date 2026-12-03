use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    time::Duration,
};

use chrono::{DateTime, Days, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, TimeZone};
use ical::{IcalParser, parser::ical::component::IcalEvent, property::Property};
use reqwest::Client;
use rrule::{RRule, RRuleSet, Tz, Unvalidated};

use super::{GoogleRow, Occurrence, Source, Stamp, Window, overlay::Overlay};
use crate::feed::subscription_url;

const MAX_FEED_BYTES: usize = 16 * 1024 * 1024;

struct IcsRow {
    occurrence: Occurrence,
    colors: BTreeMap<&'static str, String>,
}

#[derive(Default)]
struct Feed {
    rows: Vec<IcsRow>,
    calendar_colors: BTreeSet<&'static str>,
    issues: usize,
}

pub async fn run(
    google: &[GoogleRow],
    window: &Window,
    ics_url: Option<&str>,
) -> Result<Overlay, String> {
    let bytes = download(ics_url).await?;
    let feed = parse(&bytes, window).map_err(str::to_owned)?;
    let pairs = match_rows(google, &feed.rows);
    let used_google: HashSet<_> = pairs.iter().map(|(google, _, _)| *google).collect();
    let used_ics: HashSet<_> = pairs.iter().map(|(_, ics, _)| *ics).collect();
    let google_only: Vec<_> = google
        .iter()
        .enumerate()
        .filter(|(i, _)| !used_google.contains(i))
        .map(|(_, row)| row.number)
        .collect();
    let ics_only: Vec<_> = (0..feed.rows.len())
        .filter(|index| !used_ics.contains(index))
        .map(|index| index + 1)
        .collect();
    let event_colors: BTreeSet<_> = feed
        .rows
        .iter()
        .flat_map(|row| row.colors.keys().copied())
        .collect();
    let metadata_missing = pairs
        .iter()
        .filter(|(g, i, _)| google[*g].explicit() && feed.rows[*i].colors.is_empty())
        .count();
    let exact_rgb = pairs
        .iter()
        .filter(|(g, i, _)| {
            let google = &google[*g];
            google.color.source.explicit()
                && feed.rows[*i]
                    .colors
                    .values()
                    .any(|ics| super::hex(ics).as_deref() == Some(google.color.accent.as_str()))
        })
        .count();

    println!(
        "ICS occurrences in the same window: {} ({} corresponding to Google).",
        feed.rows.len(),
        pairs.len()
    );
    println!(
        "Matches by identifier and occurrence: {}. Unique title and time matches: {}.",
        pairs.iter().filter(|(_, _, level)| *level < 2).count(),
        pairs.iter().filter(|(_, _, level)| *level == 2).count()
    );
    println!(
        "Unmatched Google rows ({}): {google_only:?}.",
        google_only.len()
    );
    println!("Unmatched ICS rows ({}): {ics_only:?}.", ics_only.len());
    println!(
        "ICS calendar color fields: {}. ICS event color fields: {}.",
        field_names(&feed.calendar_colors),
        field_names(&event_colors)
    );
    println!(
        "Matched occurrences with explicit Google color metadata and no ICS event color property: {metadata_missing}."
    );
    println!(
        "Matched occurrences carrying the same explicit color as hexadecimal RGB in ICS: {exact_rgb}."
    );
    if feed.issues > 0 {
        println!(
            "ICS comparison had {} unsupported or incomplete inputs. Unmatched rows can include those cases.",
            feed.issues
        );
    }
    let stable: BTreeMap<_, _> = pairs
        .into_iter()
        .filter(|(g, _, level)| *level < 2 && google[*g].color.source != Source::Fallback)
        .map(|(g, i, _)| (i, &google[g]))
        .collect();
    let mut overlay = Overlay::default();
    for (index, row) in feed.rows.into_iter().enumerate() {
        overlay.insert(
            &row.occurrence,
            stable.get(&index).map(|row| row.event_color()),
            window,
        );
    }
    Ok(overlay)
}

fn field_names(fields: &BTreeSet<&'static str>) -> String {
    if fields.is_empty() {
        "none".to_owned()
    } else {
        fields.iter().copied().collect::<Vec<_>>().join(", ")
    }
}

async fn download(raw: Option<&str>) -> Result<Vec<u8>, String> {
    let url = raw
        .and_then(subscription_url)
        .ok_or("Set an HTTPS or webcal subscription URL in Settings or RUSTYWALL_ICS_URL.")?;
    let client = Client::builder()
        .https_only(true)
        .referer(false)
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|_| "Could not initialize the ICS comparison client.")?;
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|_| "Could not download the configured ICS feed for comparison.")?;
    if !response.status().is_success() {
        return Err(format!(
            "Configured ICS feed returned HTTP {}.",
            response.status().as_u16()
        ));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "ICS comparison download was interrupted.")?
    {
        if chunk.len() > MAX_FEED_BYTES - bytes.len() {
            return Err("ICS comparison stopped at its 16 MiB limit.".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn match_rows(google: &[GoogleRow], ics: &[IcsRow]) -> Vec<(usize, usize, usize)> {
    let mut results = Vec::new();
    let mut used_google = HashSet::new();
    let mut used_ics = HashSet::new();
    for level in 0..3 {
        let mut candidates = Vec::new();
        let mut reverse = BTreeMap::new();
        for (g, row) in google
            .iter()
            .enumerate()
            .filter(|(index, _)| !used_google.contains(index))
        {
            let matches: Vec<_> = ics
                .iter()
                .enumerate()
                .filter(|(i, _)| !used_ics.contains(i))
                .filter(|(_, ics)| matches_at(&row.occurrence, &ics.occurrence, level))
                .map(|(i, _)| i)
                .collect();
            for i in &matches {
                *reverse.entry(*i).or_insert(0) += 1;
            }
            if let [i] = matches.as_slice() {
                candidates.push((g, *i));
            }
        }
        for (g, i) in candidates.into_iter().filter(|(_, i)| reverse[i] == 1) {
            used_google.insert(g);
            used_ics.insert(i);
            results.push((g, i, level));
        }
    }
    results
}

fn matches_at(google: &Occurrence, ics: &Occurrence, level: usize) -> bool {
    let same_id = || {
        google.ids.iter().any(|g| {
            ics.ids.iter().any(|i| {
                g == i
                    || g.strip_suffix("@google.com") == Some(i)
                    || i.strip_suffix("@google.com") == Some(g)
            })
        })
    };
    match level {
        0 => google.original.is_some() && google.original == ics.original && same_id(),
        1 => google.start == ics.start && same_id(),
        _ => {
            google.start == ics.start
                && !google.title.is_empty()
                && google.title != "Busy"
                && google
                    .title
                    .split_whitespace()
                    .eq(ics.title.split_whitespace())
                && (google.end.is_none() || ics.end.is_none() || google.end == ics.end)
        }
    }
}

fn parse(bytes: &[u8], window: &Window) -> Result<Feed, &'static str> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let mut calendars = IcalParser::new(bytes).peekable();
    if calendars.peek().is_none() {
        return Err("The configured ICS feed contains no calendar.");
    }
    let mut feed = Feed::default();
    for calendar in calendars {
        let mut calendar =
            calendar.map_err(|_| "Could not parse the configured ICS feed for comparison.")?;
        feed.calendar_colors
            .extend(color_fields(&calendar.properties).into_keys());
        for event in &mut calendar.events {
            for property in &mut event.properties {
                property.name.make_ascii_uppercase();
            }
        }
        feed.add(&calendar.events, window);
    }
    Ok(feed)
}

impl Feed {
    fn add(&mut self, events: &[IcalEvent], window: &Window) {
        let masters: BTreeMap<_, _> = events
            .iter()
            .filter(|event| property(event, "RECURRENCE-ID").is_none())
            .filter_map(|event| Some((value(event, "UID")?, event)))
            .collect();
        let mut changes = HashSet::new();
        for (event, recurrence) in events
            .iter()
            .filter_map(|event| Some((event, property(event, "RECURRENCE-ID")?)))
        {
            let uid = value(event, "UID");
            let master = uid.and_then(|uid| masters.get(uid).copied());
            let master_start = master.and_then(|event| event_moment(event, "DTSTART", Tz::LOCAL));
            let zone = master_start.map_or(Tz::LOCAL, |start| start.time.timezone());
            let Some(original) =
                moment(recurrence, recurrence.value.as_deref().unwrap_or(""), zone)
            else {
                self.issues += 1;
                continue;
            };
            if param(recurrence, "RANGE").is_some() {
                self.issues += 1;
            }
            if let Some(uid) = uid {
                changes.insert((uid, original.stamp()));
            }
            if cancelled(event) {
                continue;
            }
            let start = if property(event, "DTSTART").is_some() {
                event_moment(event, "DTSTART", zone)
            } else {
                Some(original)
            };
            let Some(start) = start else {
                self.issues += 1;
                continue;
            };
            let span =
                if property(event, "DTEND").is_some() || property(event, "DURATION").is_some() {
                    span(event, start)
                } else {
                    master
                        .zip(master_start)
                        .filter(|(_, original)| original.day == start.day)
                        .map_or_else(
                            || span(event, start),
                            |(master, original)| span(master, original),
                        )
                };
            let Some(span) = span else {
                self.issues += 1;
                continue;
            };
            self.push(event, master, start, span, Some(original.stamp()), window);
        }

        for event in events
            .iter()
            .filter(|event| property(event, "RECURRENCE-ID").is_none() && !cancelled(event))
        {
            let Some(start) = event_moment(event, "DTSTART", Tz::LOCAL) else {
                self.issues += 1;
                continue;
            };
            let Some(span) = span(event, start) else {
                self.issues += 1;
                continue;
            };
            let recurring = event.properties.iter().any(|property| {
                matches!(
                    property.name.as_str(),
                    "RRULE" | "RDATE" | "EXDATE" | "EXRULE"
                )
            });
            let dates = if recurring {
                expand(event, start, span, window, &mut self.issues)
            } else {
                BTreeSet::from([start.time])
            };
            for time in dates {
                let start = Moment {
                    time: time.with_timezone(&start.time.timezone()),
                    ..start
                };
                let stamp = start.stamp();
                if !value(event, "UID").is_some_and(|uid| changes.contains(&(uid, stamp))) {
                    self.push(event, None, start, span, recurring.then_some(stamp), window);
                }
            }
        }
    }

    fn push(
        &mut self,
        event: &IcalEvent,
        master: Option<&IcalEvent>,
        start: Moment,
        span: Span,
        original: Option<Stamp>,
        window: &Window,
    ) {
        let Some(end) = start
            .time
            .checked_add_days(Days::new(span.days))
            .and_then(|time| time.checked_add_signed(span.elapsed))
        else {
            self.issues += 1;
            return;
        };
        let title = value(event, "SUMMARY")
            .or_else(|| value(master?, "SUMMARY"))
            .map(unescape)
            .unwrap_or_else(|| "Busy".to_owned());
        let occurrence = Occurrence {
            ids: value(event, "UID").into_iter().map(str::to_owned).collect(),
            title,
            start: start.stamp(),
            original,
            end: Some(Moment { time: end, ..start }.stamp()),
        };
        if window.includes(&occurrence) {
            let source_colors = color_fields(&event.properties);
            let colors = if source_colors.is_empty() {
                master.map_or(source_colors, |master| color_fields(&master.properties))
            } else {
                source_colors
            };
            self.rows.push(IcsRow { occurrence, colors });
        }
    }
}

#[derive(Clone, Copy)]
struct Moment {
    time: DateTime<Tz>,
    day: bool,
}

impl Moment {
    fn stamp(self) -> Stamp {
        if self.day {
            Stamp::Date(self.time.date_naive())
        } else {
            Stamp::Instant(self.time.to_utc())
        }
    }
}

fn event_moment(event: &IcalEvent, field: &str, fallback: Tz) -> Option<Moment> {
    let property = property(event, field)?;
    moment(property, property.value.as_deref()?, fallback)
}

fn moment(property: &Property, raw: &str, fallback: Tz) -> Option<Moment> {
    if let Ok(date) = NaiveDate::parse_from_str(raw, "%Y%m%d") {
        return Some(Moment {
            time: Tz::UTC.from_utc_datetime(&date.and_time(NaiveTime::MIN)),
            day: true,
        });
    }
    let (raw, zone) = if let Some(utc) = raw.strip_suffix('Z') {
        (utc, Tz::UTC)
    } else {
        let zone = match param(property, "TZID") {
            Some(zone) => Tz::from(zone.parse::<chrono_tz::Tz>().ok()?),
            None => fallback,
        };
        (raw, zone)
    };
    let time = NaiveDateTime::parse_from_str(raw, "%Y%m%dT%H%M%S")
        .ok()?
        .and_local_timezone(zone)
        .earliest()?;
    Some(Moment { time, day: false })
}

#[derive(Clone, Copy)]
struct Span {
    days: u64,
    elapsed: TimeDelta,
}

fn span(event: &IcalEvent, start: Moment) -> Option<Span> {
    if property(event, "DTEND").is_some() {
        let end = event_moment(event, "DTEND", start.time.timezone())?;
        return (start.day == end.day && end.time >= start.time).then_some(Span {
            days: 0,
            elapsed: end.time - start.time,
        });
    }
    let Some(raw) = value(event, "DURATION") else {
        return Some(Span {
            days: u64::from(start.day),
            elapsed: TimeDelta::zero(),
        });
    };
    let raw = raw.trim_start_matches('+').strip_prefix('P')?;
    let (date, time) = raw.split_once('T').unwrap_or((raw, ""));
    fn units(mut raw: &str, suffixes: &[(char, u64)]) -> Option<u64> {
        let mut total = 0_u64;
        for &(suffix, multiplier) in suffixes {
            if let Some((count, rest)) = raw.split_once(suffix) {
                total = total.checked_add(count.parse::<u64>().ok()?.checked_mul(multiplier)?)?;
                raw = rest;
            }
        }
        raw.is_empty().then_some(total)
    }
    let days = units(date, &[('W', 7), ('D', 1)])?;
    let seconds = units(time, &[('H', 3600), ('M', 60), ('S', 1)])?;
    Some(Span {
        days,
        elapsed: TimeDelta::try_seconds(i64::try_from(seconds).ok()?)?,
    })
}

fn expand(
    event: &IcalEvent,
    start: Moment,
    span: Span,
    window: &Window,
    issues: &mut usize,
) -> BTreeSet<DateTime<Tz>> {
    let mut set = RRuleSet::new(start.time).rdate(start.time);
    for property in &event.properties {
        let Some(raw) = property.value.as_deref() else {
            continue;
        };
        match property.name.as_str() {
            "RRULE" => {
                let normalized;
                let raw = if start.day {
                    normalized = raw
                        .split(';')
                        .map(|part| match part.strip_prefix("UNTIL=") {
                            Some(date) if date.len() == 8 => format!("UNTIL={date}T235959Z"),
                            _ => part.to_owned(),
                        })
                        .collect::<Vec<_>>()
                        .join(";");
                    normalized.as_str()
                } else {
                    raw
                };
                match raw
                    .parse::<RRule<Unvalidated>>()
                    .and_then(|rule| rule.validate(start.time))
                {
                    Ok(rule) => set = set.rrule(rule),
                    Err(_) => *issues += 1,
                }
            }
            "EXDATE" | "RDATE" => {
                for raw in raw.split(',') {
                    match moment(property, raw, start.time.timezone())
                        .filter(|date| date.day == start.day)
                    {
                        Some(date) if property.name == "RDATE" => set = set.rdate(date.time),
                        Some(date) => set = set.exdate(date.time),
                        None => *issues += 1,
                    }
                }
            }
            "EXRULE" => *issues += 1,
            _ => {}
        }
    }

    let (min, max) = if start.day {
        (
            window.from.and_time(NaiveTime::MIN).and_utc(),
            window.until.and_time(NaiveTime::MIN).and_utc(),
        )
    } else {
        (window.min.to_utc(), window.max.to_utc())
    };
    let days = span.days.saturating_add(2);
    let min = min
        .checked_sub_days(Days::new(days))
        .and_then(|min| min.checked_sub_signed(span.elapsed));
    let mut dates = BTreeSet::new();
    for (index, date) in set.limit().into_iter().enumerate() {
        if date.to_utc() >= max {
            break;
        }
        if index >= 100_000 || dates.len() >= 2048 {
            *issues += 1;
            break;
        }
        if min.is_none_or(|min| date.to_utc() >= min) {
            dates.insert(date);
        }
    }
    dates
}

fn property<'a>(event: &'a IcalEvent, name: &str) -> Option<&'a Property> {
    event
        .properties
        .iter()
        .find(|property| property.name == name)
}

fn value<'a>(event: &'a IcalEvent, name: &str) -> Option<&'a str> {
    property(event, name)?.value.as_deref()
}

fn param<'a>(property: &'a Property, name: &str) -> Option<&'a str> {
    let (_, values) = property
        .params
        .as_ref()?
        .iter()
        .find(|(key, _)| key == name)?;
    values.first().map(String::as_str)
}

fn cancelled(event: &IcalEvent) -> bool {
    value(event, "STATUS").is_some_and(|status| status.eq_ignore_ascii_case("CANCELLED"))
}

fn unescape(text: &str) -> String {
    let mut chars = text.chars();
    let mut decoded = String::new();
    while let Some(character) = chars.next() {
        decoded.push(match character {
            '\\' => match chars.next() {
                Some('n' | 'N') => ' ',
                Some(character) => character,
                None => '\\',
            },
            character => character,
        });
    }
    decoded
}

fn color_fields(properties: &[Property]) -> BTreeMap<&'static str, String> {
    const NAMES: [&str; 6] = [
        "COLOR",
        "X-APPLE-CALENDAR-COLOR",
        "X-CALENDAR-COLOR",
        "X-GOOGLE-CALENDAR-COLOR",
        "X-GOOGLE-COLOR",
        "X-GOOGLE-COLOR-ID",
    ];
    properties
        .iter()
        .filter_map(|property| {
            let name = NAMES
                .into_iter()
                .find(|name| property.name.eq_ignore_ascii_case(name))?;
            let value = property.value.as_deref()?.trim();
            (!value.is_empty()).then(|| (name, value.to_owned()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calendar_date(day: &str) -> Stamp {
        Stamp::Date(day.parse().unwrap())
    }

    fn google(
        number: usize,
        ids: &[&str],
        title: &str,
        start: Stamp,
        original: Option<Stamp>,
    ) -> GoogleRow {
        GoogleRow {
            number,
            occurrence: Occurrence {
                ids: ids.iter().map(|id| (*id).to_owned()).collect(),
                title: title.to_owned(),
                start,
                original,
                end: None,
            },
            color: super::super::resolve(None, None, None),
            legacy_id: None,
            label_id: None,
            unknown_label: false,
            unknown_legacy: false,
        }
    }

    #[test]
    fn matches_recurring_occurrences_by_uid_and_original_start() {
        let input = b"BEGIN:VCALENDAR
VERSION:2.0
X-APPLE-CALENDAR-COLOR:#99ccbb
BEGIN:VEVENT
UID:series@google.com
DTSTART;VALUE=DATE:20261124
RRULE:FREQ=WEEKLY;UNTIL=20261215
COLOR:#cc88aa
SUMMARY:Original
EXDATE;VALUE=DATE:20261208
END:VEVENT
BEGIN:VEVENT
UID:series@google.com
RECURRENCE-ID;VALUE=DATE:20261201
DTSTART;VALUE=DATE:20261202
SUMMARY:Moved
END:VEVENT
BEGIN:VEVENT
UID:series@google.com
RECURRENCE-ID;VALUE=DATE:20261215
STATUS:CANCELLED
END:VEVENT
END:VCALENDAR
";
        let window = Window::at("2026-11-24".parse().unwrap()).unwrap();
        let feed = parse(input, &window).unwrap();
        assert_eq!(feed.issues, 0);
        assert_eq!(feed.rows.len(), 2);
        assert!(feed.calendar_colors.contains("X-APPLE-CALENDAR-COLOR"));
        assert_eq!(feed.rows[0].colors.get("COLOR").unwrap(), "#cc88aa");
        let events = [
            google(
                1,
                &["series"],
                "Changed in Google",
                calendar_date("2026-12-03"),
                Some(calendar_date("2026-12-01")),
            ),
            google(
                2,
                &["series"],
                "Original",
                calendar_date("2026-11-24"),
                Some(calendar_date("2026-11-24")),
            ),
        ];
        assert_eq!(match_rows(&events, &feed.rows), [(0, 0, 0), (1, 1, 0)]);
    }

    #[test]
    fn refuses_ambiguous_title_matches_when_identifiers_are_different() {
        let date = calendar_date("2026-11-24");
        let ics = [IcsRow {
            occurrence: google(1, &["ical"], "Same title", date, None).occurrence,
            colors: BTreeMap::new(),
        }];
        let rows = [
            google(1, &["google-a"], "Same title", date, None),
            google(2, &["google-b"], "Same title", date, None),
        ];
        assert!(match_rows(&rows, &ics).is_empty());
        assert_eq!(match_rows(&rows[..1], &ics), [(0, 0, 2)]);
    }
}
