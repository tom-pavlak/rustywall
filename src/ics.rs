mod time_zone;

use time_zone::FeedZone;

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Days, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, TimeZone};
use ical::{IcalParser, parser::ical::component::IcalEvent, property::Property};
use rrule::{
    Frequency, ParseError, RRule, RRuleError, RRuleSet, Tz, Unvalidated, Validated, ValidationError,
};

use crate::calendar::{CalendarData, DISCOVERY_DAYS, EventId, Occurrence, OccurrenceId, Stamp};

const EXPANSION_LIMIT: &str = "the calendar exceeded the feed-wide expansion limit";
const MAX_EXPANDED_BYTES: usize = 32 * 1024 * 1024;
const MAX_ITERATIONS: usize = 500_000;

struct ImportBudget {
    bytes: usize,
    iterations: usize,
}

fn check_rule_size(rule: &RRule<Validated>) -> Result<(), &'static str> {
    // rrule buffers one frequency period before yielding its first occurrence.
    let (days, hours, minutes) = match rule.get_freq() {
        Frequency::Yearly => (373, rule.get_by_hour().len(), rule.get_by_minute().len()),
        Frequency::Monthly => (31, rule.get_by_hour().len(), rule.get_by_minute().len()),
        Frequency::Weekly => (7, rule.get_by_hour().len(), rule.get_by_minute().len()),
        Frequency::Daily => (1, rule.get_by_hour().len(), rule.get_by_minute().len()),
        Frequency::Hourly => (1, 1, rule.get_by_minute().len()),
        Frequency::Minutely | Frequency::Secondly => (1, 1, 1),
    };
    let candidates = days * hours.max(1) * minutes.max(1) * rule.get_by_second().len().max(1);
    if candidates > 32_768 {
        return Err(EXPANSION_LIMIT);
    }
    Ok(())
}

impl Default for ImportBudget {
    fn default() -> Self {
        Self {
            bytes: MAX_EXPANDED_BYTES,
            iterations: MAX_ITERATIONS,
        }
    }
}

impl ImportBudget {
    fn spend(remaining: &mut usize, amount: usize) -> Result<(), &'static str> {
        *remaining = remaining.checked_sub(amount).ok_or(EXPANSION_LIMIT)?;
        Ok(())
    }
}

type ImportIssues = BTreeMap<&'static str, usize>;

pub fn parse(
    bytes: &[u8],
    from: NaiveDate,
    until: NaiveDate,
) -> Result<CalendarData, &'static str> {
    parse_for_display(bytes, from, until, from)
}

pub fn parse_for_display(
    bytes: &[u8],
    from: NaiveDate,
    until: NaiveDate,
    discovery_start: NaiveDate,
) -> Result<CalendarData, &'static str> {
    let horizon = discovery_start + Days::new(DISCOVERY_DAYS + 7);
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let mut calendars = IcalParser::new(bytes).peekable();
    if calendars.peek().is_none() {
        return Err("the response contained no iCalendar data");
    }

    let mut data = CalendarData::default();
    let mut budget = ImportBudget::default();
    for calendar in calendars {
        let mut calendar = calendar.map_err(|_| "the response was not a valid iCalendar feed")?;
        if data.name.is_none() {
            data.name = calendar.properties.iter().find_map(|property| {
                (property.name.eq_ignore_ascii_case("X-WR-CALNAME")
                    || property.name.eq_ignore_ascii_case("NAME"))
                .then(|| {
                    property
                        .value
                        .as_deref()
                        .filter(|name| !name.trim().is_empty())
                })
                .flatten()
                .map(decode_text)
            });
        }
        for event in &mut calendar.events {
            for property in &mut event.properties {
                property.name.make_ascii_uppercase();
            }
        }
        let mut zones = HashMap::new();
        for definition in &calendar.timezones {
            if let Some(id) = properties_value(&definition.properties, "TZID")
                && let Some(zone) = FeedZone::parse(definition, &mut budget)?
            {
                zones.insert(id, zone);
            }
        }
        data.add_events(
            &calendar.events,
            &zones,
            (from, until),
            horizon,
            &mut budget,
        )?;
    }
    data.sort_days();
    Ok(data)
}

impl CalendarData {
    fn add_events(
        &mut self,
        events: &[IcalEvent],
        zones: &HashMap<&str, FeedZone>,
        (from, until): (NaiveDate, NaiveDate),
        horizon: NaiveDate,
        budget: &mut ImportBudget,
    ) -> Result<(), &'static str> {
        let masters: HashMap<_, _> = events
            .iter()
            .filter(|event| property(event, "RECURRENCE-ID").is_none())
            .filter_map(|event| Some((value(event, "UID")?, event)))
            .collect();
        let mut replaced = HashSet::new();

        for (event, recurrence) in events
            .iter()
            .filter_map(|event| Some((event, property(event, "RECURRENCE-ID")?)))
        {
            let uid = value(event, "UID");
            let master = uid.and_then(|uid| masters.get(uid).copied());
            let master_start = master
                .and_then(|event| event_date(event, "DTSTART", Zone::Named(Tz::LOCAL), zones));
            let original_zone = master_start.map_or(Zone::Named(Tz::LOCAL), |date| date.zone);
            let Some(original) = property_date(recurrence, original_zone, zones) else {
                record_issue(
                    &mut self.issues,
                    date_issue(Some(recurrence), "invalid recurrence ID", zones),
                );
                continue;
            };
            if parameter(recurrence, "RANGE").is_some() {
                record_issue(&mut self.issues, "unsupported recurrence range");
            }
            if let Some(uid) = uid {
                replaced.insert((uid, original.stamp()));
            }
            if cancelled(event) || master.is_some_and(cancelled) {
                continue;
            }
            let start = if property(event, "DTSTART").is_some() {
                event_date(event, "DTSTART", original_zone, zones)
            } else {
                Some(original)
            };
            let Some(start) = start else {
                record_issue(
                    &mut self.issues,
                    date_issue(property(event, "DTSTART"), "invalid event start", zones),
                );
                continue;
            };
            let Ok(duration) = span(event, start, zones) else {
                record_issue(
                    &mut self.issues,
                    date_issue(
                        property(event, "DTEND"),
                        "invalid event end or duration",
                        zones,
                    ),
                );
                continue;
            };
            let inherited_span = master
                .zip(master_start)
                .filter(|(_, base)| base.all_day == start.all_day)
                .and_then(|(event, base)| span(event, base, zones).ok().flatten());
            let duration = duration
                .or(inherited_span)
                .unwrap_or_else(|| Span::default_for(start));
            let id = uid.map(|uid| {
                let original = master_start
                    .filter(|base| base.all_day == original.all_day)
                    .map_or_else(
                        || original.recurrence_id(),
                        |base| base.recurrence_id_at(original.stamp()),
                    );
                EventId {
                    uid: uid.to_owned(),
                    occurrence: Some(original),
                }
            });
            self.add_ics(
                id,
                start,
                duration,
                summary(event, master).as_deref(),
                (from, until),
                budget,
            )?;
        }

        for event in events
            .iter()
            .filter(|event| property(event, "RECURRENCE-ID").is_none() && !cancelled(event))
        {
            let uid = value(event, "UID");
            let Some(start) = event_date(event, "DTSTART", Zone::Named(Tz::LOCAL), zones) else {
                record_issue(
                    &mut self.issues,
                    date_issue(
                        property(event, "DTSTART"),
                        "missing or invalid event start",
                        zones,
                    ),
                );
                continue;
            };
            let Ok(duration) = span(event, start, zones) else {
                record_issue(
                    &mut self.issues,
                    date_issue(
                        property(event, "DTEND"),
                        "invalid event end or duration",
                        zones,
                    ),
                );
                continue;
            };
            let duration = duration.unwrap_or_else(|| Span::default_for(start));
            let name = summary(event, None);
            let recurring = event
                .properties
                .iter()
                .any(|property| matches!(property.name.as_str(), "RRULE" | "RDATE" | "EXDATE"));
            let dates = occurrences(
                event,
                start,
                duration,
                from,
                horizon,
                (zones, &mut self.issues, budget),
                |date| uid.is_some_and(|uid| replaced.contains(&(uid, date))),
            )?;
            for occurrence in dates {
                let id = uid.map(|uid| EventId {
                    uid: uid.to_owned(),
                    occurrence: recurring.then(|| occurrence.recurrence_id()),
                });
                self.add_ics(
                    id,
                    occurrence,
                    duration,
                    name.as_deref(),
                    (from, until),
                    budget,
                )?;
            }
        }
        Ok(())
    }

    fn add_ics(
        &mut self,
        id: Option<EventId>,
        start: Moment,
        duration: Span,
        title: Option<&str>,
        (from, until): (NaiveDate, NaiveDate),
        budget: &mut ImportBudget,
    ) -> Result<(), &'static str> {
        let Some(end) = duration.end(start) else {
            record_issue(&mut self.issues, "unresolvable event end");
            return Ok(());
        };
        let start = start.stamp();
        let end = Some(end);
        let last = start.last_day(end);
        if last < from {
            return Ok(());
        }
        let first = start.local().0.max(from);
        let projected = (until.min(last.succ_opt().unwrap_or(last)) - first)
            .num_days()
            .max(0) as usize;
        let title_bytes = title.unwrap_or("Busy").len();
        let occurrence_bytes = std::mem::size_of::<Occurrence>()
            + title_bytes
            + id.as_ref().map_or(0, |id| id.uid.len());
        let projected_bytes =
            projected * (std::mem::size_of::<crate::calendar::Event>() + title_bytes);
        ImportBudget::spend(&mut budget.bytes, occurrence_bytes + projected_bytes)?;
        self.add(
            Occurrence {
                id,
                untitled: title.is_none(),
                title: title.unwrap_or("Busy").to_owned(),
                start,
                end,
                color: None,
            },
            from,
            until,
        );
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Zone<'a> {
    Named(Tz),
    Feed(&'a FeedZone),
}

#[derive(Clone, Copy)]
struct Moment<'a> {
    // The recurrence engine uses an ordinary UTC clock for feed-defined civil dates.
    time: DateTime<Tz>,
    zone: Zone<'a>,
    all_day: bool,
    instant_override: Option<DateTime<chrono::Utc>>,
}

impl Moment<'_> {
    fn instant(self) -> DateTime<chrono::Utc> {
        if let Some(instant) = self.instant_override {
            return instant;
        }
        match self.zone {
            Zone::Named(_) => self.time.to_utc(),
            Zone::Feed(zone) => zone.to_utc(self.time.naive_utc()).and_utc(),
        }
    }

    fn stamp(self) -> Stamp {
        if self.all_day {
            Stamp::Date(self.time.date_naive())
        } else {
            Stamp::Instant(self.instant())
        }
    }

    fn recurrence_id(self) -> OccurrenceId {
        self.recurrence_id_at(self.stamp())
    }

    fn recurrence_id_at(self, stamp: Stamp) -> OccurrenceId {
        if let (Zone::Named(zone), Stamp::Instant(instant)) = (self.zone, stamp)
            && zone == Tz::LOCAL
        {
            OccurrenceId::IcsFloating(instant.with_timezone(&Tz::LOCAL).naive_local())
        } else {
            OccurrenceId::Ics(stamp)
        }
    }

    fn at(self, stamp: Stamp) -> Self {
        match stamp {
            Stamp::Date(date) => Self {
                time: Tz::UTC.from_utc_datetime(&date.and_time(NaiveTime::MIN)),
                ..self
            },
            Stamp::Instant(instant) => match self.zone {
                Zone::Named(zone) => Self {
                    time: instant.with_timezone(&zone),
                    ..self
                },
                Zone::Feed(zone) => Self {
                    time: Tz::UTC.from_utc_datetime(&zone.to_local(instant.naive_utc())),
                    instant_override: Some(instant),
                    ..self
                },
            },
        }
    }
}

#[derive(Clone, Copy)]
struct Span {
    days: u64,
    seconds: i64,
}

impl Span {
    fn default_for(start: Moment) -> Self {
        Self {
            days: u64::from(start.all_day),
            seconds: 0,
        }
    }

    fn end(self, start: Moment) -> Option<Stamp> {
        let mut end = start;
        if self.days != 0 {
            end.time = start.time.checked_add_days(Days::new(self.days))?;
            end.instant_override = None;
        }
        let seconds = TimeDelta::try_seconds(self.seconds)?;
        if start.all_day {
            Some(Stamp::Date(
                end.time.checked_add_signed(seconds)?.date_naive(),
            ))
        } else {
            Some(Stamp::Instant(end.instant().checked_add_signed(seconds)?))
        }
    }
}

fn span(
    event: &IcalEvent,
    start: Moment,
    zones: &HashMap<&str, FeedZone>,
) -> Result<Option<Span>, ()> {
    if property(event, "DTEND").is_some() {
        let end = event_date(event, "DTEND", start.zone, zones).ok_or(())?;
        let seconds = (end.instant() - start.instant()).num_seconds();
        if start.all_day != end.all_day || seconds < 0 {
            return Err(());
        }
        return Ok(Some(Span { days: 0, seconds }));
    }
    value(event, "DURATION").map(parse_duration).transpose()
}

fn parse_duration(value: &str) -> Result<Span, ()> {
    let value = value
        .strip_prefix('+')
        .unwrap_or(value)
        .strip_prefix('P')
        .ok_or(())?;
    if value.is_empty() {
        return Err(());
    }
    let (days, time) = value.split_once('T').unwrap_or((value, ""));
    let days = duration_units(days, &[('W', 7), ('D', 1)])?;
    let seconds = duration_units(time, &[('H', 3600), ('M', 60), ('S', 1)])?;
    Ok(Span {
        days,
        seconds: seconds.try_into().map_err(|_| ())?,
    })
}

fn duration_units(mut value: &str, units: &[(char, u64)]) -> Result<u64, ()> {
    let mut sum = 0_u64;
    for &(suffix, factor) in units {
        if let Some((number, rest)) = value.split_once(suffix) {
            let number = number.parse::<u64>().map_err(|_| ())?;
            sum = sum
                .checked_add(number.checked_mul(factor).ok_or(())?)
                .ok_or(())?;
            value = rest;
        }
    }
    if value.is_empty() { Ok(sum) } else { Err(()) }
}

fn occurrences<'a>(
    event: &IcalEvent,
    start: Moment<'a>,
    duration: Span,
    from: NaiveDate,
    horizon: NaiveDate,
    (zones, issues, budget): (
        &'a HashMap<&str, FeedZone>,
        &mut ImportIssues,
        &mut ImportBudget,
    ),
    replaced: impl Fn(Stamp) -> bool,
) -> Result<Vec<Moment<'a>>, &'static str> {
    let mut rules = Vec::new();
    let mut has_recurrence = false;
    let mut additions = vec![start];
    let mut exclusions = HashSet::new();
    for property in &event.properties {
        let Some(value) = property.value.as_deref() else {
            continue;
        };
        match property.name.as_str() {
            "RRULE" => {
                has_recurrence = true;
                match recurrence_rule(value, start) {
                    Ok(rule) => {
                        check_rule_size(&rule)?;
                        rules.push((rule, utc_until(value)));
                    }
                    Err(error) => record_issue(issues, recurrence_issue(error)),
                }
            }
            "RDATE" | "EXDATE" => {
                has_recurrence = true;
                for date in value.split(',') {
                    ImportBudget::spend(&mut budget.iterations, 1)?;
                    let parsed =
                        zone(property, start.zone, zones).and_then(|zone| parse_date(date, zone));
                    if let Some(date) = parsed.filter(|date| date.all_day == start.all_day) {
                        if property.name == "RDATE" {
                            additions.push(start.at(date.stamp()));
                        } else {
                            exclusions.insert(date.stamp());
                        }
                    } else {
                        record_issue(
                            issues,
                            date_issue(
                                Some(property),
                                "invalid or unsupported recurrence date",
                                zones,
                            ),
                        );
                    }
                }
            }
            "EXRULE" => record_issue(issues, "unsupported recurrence exclusion rule"),
            _ => {}
        }
    }

    if !has_recurrence {
        return Ok((!replaced(start.stamp()))
            .then_some(start)
            .into_iter()
            .collect());
    }

    let lookback = duration
        .days
        .saturating_add(duration.seconds as u64 / 86400)
        .saturating_add(2);
    let lower = from.checked_sub_days(Days::new(lookback)).unwrap_or(from);
    let mut dates = BTreeMap::new();
    let include = |stamp| !exclusions.contains(&stamp) && !replaced(stamp);
    for date in additions {
        let stamp = date.stamp();
        if stamp.local().0 >= lower && include(stamp) {
            dates.insert(stamp, date);
        }
    }
    for (rule, until) in rules {
        let mut beyond = 0;
        for (index, time) in RRuleSet::new(start.time)
            .rrule(rule)
            .limit()
            .into_iter()
            .enumerate()
        {
            ImportBudget::spend(&mut budget.iterations, 1)?;
            if index >= 100_000 || dates.len() >= 2048 {
                record_issue(issues, "recurrence expansion limit reached");
                break;
            }
            let date = Moment { time, ..start };
            let stamp = date.stamp();
            if matches!(stamp, Stamp::Instant(instant) if until.is_some_and(|until| instant > until))
            {
                continue;
            }
            let local_day = stamp.local().0;
            if local_day < lower || !include(stamp) {
                continue;
            }
            dates.insert(stamp, date);
            beyond += u8::from(local_day >= horizon);
            if beyond == 2 {
                break;
            }
        }
    }
    if dates.len() > 2048 {
        record_issue(issues, "recurrence expansion limit reached");
    }
    // Keep the first two sparse occurrences beyond the normal discovery window.
    let mut beyond = 0;
    Ok(dates
        .into_iter()
        .take(2048)
        .take_while(|(stamp, _)| {
            beyond += u8::from(stamp.local().0 >= horizon);
            beyond <= 2
        })
        .map(|(_, date)| date)
        .collect())
}

fn utc_until(rule: &str) -> Option<DateTime<chrono::Utc>> {
    let value = rule
        .split(';')
        .find_map(|part| part.strip_prefix("UNTIL="))?;
    parse_local(value.strip_suffix('Z')?).map(|date| date.and_utc())
}

fn localize_until(rule: &str, until: NaiveDateTime) -> String {
    rule.split(';')
        .map(|part| {
            if part.starts_with("UNTIL=") {
                format!("UNTIL={}Z", until.format("%Y%m%dT%H%M%S"))
            } else {
                part.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(";")
}

fn recurrence_rule(raw: &str, start: Moment) -> Result<RRule<Validated>, RRuleError> {
    let normalized;
    let raw = if start.all_day {
        // All-day recurrences use UTC internally so they keep their civil dates.
        // Keep the final day inclusive when passing a DATE limit to rrule.
        normalized = raw
            .split(';')
            .map(|part| match part.strip_prefix("UNTIL=") {
                Some(date) if date.len() == 8 && date.bytes().all(|byte| byte.is_ascii_digit()) => {
                    format!("UNTIL={date}T235959Z")
                }
                _ => part.to_owned(),
            })
            .collect::<Vec<_>>()
            .join(";");
        &normalized
    } else if let (Zone::Feed(_), Some(until)) = (start.zone, utc_until(raw)) {
        // Every supported offset is less than 24 hours. Check the exact instant after expansion.
        normalized = localize_until(raw, until.naive_utc() + TimeDelta::days(1));
        &normalized
    } else {
        raw
    };
    raw.parse::<RRule<Unvalidated>>()?.validate(start.time)
}

fn recurrence_issue(error: RRuleError) -> &'static str {
    match error {
        RRuleError::ValidationError(ValidationError::UntilBeforeStart { .. }) => {
            "recurrence ends before it starts"
        }
        RRuleError::ValidationError(ValidationError::DtStartUntilMismatchTimezone { .. })
        | RRuleError::ParserError(ParseError::DtStartUntilMismatchTimezone) => {
            "recurrence end has an incompatible time zone"
        }
        RRuleError::ParserError(
            ParseError::InvalidDateTime { .. }
            | ParseError::InvalidDateTimeInLocalTimezone { .. }
            | ParseError::DateTimeInLocalTimezoneIsAmbiguous { .. },
        ) => "invalid or ambiguous recurrence end",
        RRuleError::ParserError(ParseError::InvalidFrequency(_)) => "invalid recurrence frequency",
        RRuleError::ParserError(ParseError::UnrecognizedParameter(_)) => {
            "unrecognized recurrence field"
        }
        RRuleError::ParserError(ParseError::DuplicateProperty(_)) => "duplicate recurrence field",
        _ => "invalid or unsupported recurrence rule",
    }
}

fn record_issue(issues: &mut ImportIssues, issue: &'static str) {
    *issues.entry(issue).or_default() += 1;
}

fn date_issue(
    property: Option<&Property>,
    fallback: &'static str,
    zones: &HashMap<&str, FeedZone>,
) -> &'static str {
    if property.is_some_and(|property| zone(property, Zone::Named(Tz::LOCAL), zones).is_none()) {
        "unrecognized time zone"
    } else {
        fallback
    }
}

fn event_date<'a>(
    event: &IcalEvent,
    name: &str,
    fallback: Zone<'a>,
    zones: &'a HashMap<&str, FeedZone>,
) -> Option<Moment<'a>> {
    property_date(property(event, name)?, fallback, zones)
}

fn property_date<'a>(
    property: &Property,
    fallback: Zone<'a>,
    zones: &'a HashMap<&str, FeedZone>,
) -> Option<Moment<'a>> {
    parse_date(property.value.as_deref()?, zone(property, fallback, zones)?)
}

fn parse_local(value: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(value, "%Y%m%dT%H%M%S").ok()
}

fn parse_date<'a>(value: &str, zone: Zone<'a>) -> Option<Moment<'a>> {
    if let Ok(date) = NaiveDate::parse_from_str(value, "%Y%m%d") {
        return Some(Moment {
            time: Tz::UTC.from_utc_datetime(&date.and_time(NaiveTime::MIN)),
            zone: Zone::Named(Tz::UTC),
            all_day: true,
            instant_override: None,
        });
    }
    let (value, zone) = value
        .strip_suffix('Z')
        .map_or((value, zone), |value| (value, Zone::Named(Tz::UTC)));
    let date = parse_local(value)?;
    let recurrence_zone = match zone {
        Zone::Named(zone) => zone,
        Zone::Feed(_) => Tz::UTC,
    };
    Some(Moment {
        time: recurrence_zone.from_local_datetime(&date).earliest()?,
        zone,
        all_day: false,
        instant_override: None,
    })
}

fn zone<'a>(
    property: &Property,
    fallback: Zone<'a>,
    zones: &'a HashMap<&str, FeedZone>,
) -> Option<Zone<'a>> {
    let Some(name) = parameter(property, "TZID") else {
        return Some(fallback);
    };
    zones.get(name).map(Zone::Feed).or_else(|| {
        name.parse::<chrono_tz::Tz>()
            .ok()
            .map(|zone| Zone::Named(Tz::from(zone)))
    })
}

fn properties_value<'a>(properties: &'a [Property], name: &str) -> Option<&'a str> {
    properties
        .iter()
        .find(|property| property.name.eq_ignore_ascii_case(name))?
        .value
        .as_deref()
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

fn parameter<'a>(property: &'a Property, name: &str) -> Option<&'a str> {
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

fn summary(event: &IcalEvent, master: Option<&IcalEvent>) -> Option<String> {
    value(event, "SUMMARY")
        .or_else(|| value(master?, "SUMMARY"))
        .map(decode_text)
}

fn decode_text(text: &str) -> String {
    let mut decoded = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(character) = chars.next() {
        decoded.push(if character == '\\' {
            match chars.next() {
                Some('n' | 'N') => '\n',
                Some(other) => other,
                None => '\\',
            }
        } else {
            character
        });
    }
    decoded
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Local;

    fn date(month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, month, day).unwrap()
    }

    fn fixture(events: &str) -> CalendarData {
        let ics = format!("BEGIN:VCALENDAR\nVERSION:2.0\n{events}END:VCALENDAR\n");
        let data = parse(ics.as_bytes(), date(11, 22), date(12, 21)).unwrap();
        assert!(data.issue_summary().is_none());
        data
    }

    #[test]
    fn projects_exclusive_end_dates_and_overnight_events() {
        let data = fixture(
            r"BEGIN:VEVENT
UID:holiday
DTSTART;VALUE=DATE:20261201
DTEND;VALUE=DATE:20261203
SUMMARY:School\, off
END:VEVENT
BEGIN:VEVENT
UID:overnight
DTSTART:20261123T230000
DURATION:PT2H
SUMMARY:Overnight
END:VEVENT
BEGIN:VEVENT
UID:midnight
DTSTART:20261125T230000
DTEND:20261126T000000
SUMMARY:Ends at midnight
END:VEVENT
",
        );
        assert_eq!(data.events[&date(12, 1)][0].title, "School, off");
        assert!(data.events[&date(12, 2)][0].start.is_none());
        assert!(!data.events.contains_key(&date(12, 3)));
        let overnight = &data.events[&date(11, 23)][0];
        assert_eq!(overnight.start, NaiveTime::from_hms_opt(23, 0, 0));
        let continuation = &data.events[&date(11, 24)][0];
        assert!(continuation.continues && continuation.start.is_none());
        assert!(!data.events.contains_key(&date(11, 26)));
    }

    #[test]
    fn expands_series_with_exclusions_moves_cancellations_and_extra_dates() {
        let data = fixture(
            "BEGIN:VEVENT
UID:club
DTSTART;VALUE=DATE:20261122
RRULE:FREQ=WEEKLY;COUNT=5
RDATE;VALUE=DATE:20261122,20261218
EXDATE;VALUE=DATE:20261129
SUMMARY:Book club
END:VEVENT
BEGIN:VEVENT
UID:club
RECURRENCE-ID;VALUE=DATE:20261206
DTSTART;VALUE=DATE:20261207
SUMMARY:Rescheduled book club
END:VEVENT
BEGIN:VEVENT
UID:club
RECURRENCE-ID;VALUE=DATE:20261213
STATUS:CANCELLED
END:VEVENT
",
        );
        let dates: Vec<_> = data.events.keys().copied().collect();
        assert_eq!(
            dates,
            [date(11, 22), date(12, 7), date(12, 18), date(12, 20)]
        );
        assert_eq!(data.events[&date(11, 22)].len(), 1);
        assert_eq!(data.events[&date(12, 7)][0].title, "Rescheduled book club");
    }

    #[test]
    fn includes_the_last_day_of_a_date_only_series() {
        let data = fixture(
            "BEGIN:VEVENT
UID:club
DTSTART;VALUE=DATE:20261124
RRULE:FREQ=WEEKLY;UNTIL=20261208;BYDAY=TU
SUMMARY:Book club
END:VEVENT
",
        );
        let dates: Vec<_> = data.events.keys().copied().collect();
        assert_eq!(dates, [date(11, 24), date(12, 1), date(12, 8)]);
    }

    #[test]
    fn converts_named_and_utc_times_to_the_same_local_time() {
        let data = fixture(
            "BEGIN:VEVENT
UID:named
DTSTART;TZID=America/New_York:20261208T233000
SUMMARY:New_York
END:VEVENT
BEGIN:VEVENT
UID:utc
DTSTART:20261209T043000Z
SUMMARY:UTC
END:VEVENT
",
        );
        let local = chrono_tz::America::New_York
            .with_ymd_and_hms(2026, 12, 8, 23, 30, 0)
            .unwrap()
            .with_timezone(&Local);
        let shown = &data.events[&local.date_naive()];
        assert_eq!(shown.len(), 2);
        assert!(shown.iter().all(|event| event.start == Some(local.time())));
    }

    #[test]
    fn feed_defined_zones_keep_recurrences_at_local_time_across_transitions() {
        let data = fixture(
            "BEGIN:VTIMEZONE
TZID:Example/School
BEGIN:STANDARD
DTSTART:20261129T020000
RRULE:FREQ=YEARLY;BYMONTH=11;BYDAY=-1SU
TZOFFSETFROM:-0400
TZOFFSETTO:-0500
END:STANDARD
BEGIN:DAYLIGHT
DTSTART:20260308T020000
RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=2SU
TZOFFSETFROM:-0500
TZOFFSETTO:-0400
END:DAYLIGHT
END:VTIMEZONE
BEGIN:VEVENT
UID:club
DTSTART;TZID=Example/School:20261122T090000
DTEND;TZID=Example/School:20261122T100000
RRULE:FREQ=WEEKLY;UNTIL=20261213T140000Z
EXDATE:20261206T140000Z
SUMMARY:Book club
END:VEVENT
BEGIN:VEVENT
UID:club
RECURRENCE-ID:20261129T140000Z
DTSTART;TZID=Example/School:20261129T110000
SUMMARY:Rescheduled club
END:VEVENT
BEGIN:VEVENT
UID:repeated-clock
DTSTART;TZID=Example/School:20261129T013000
RDATE:20261129T063000Z
SUMMARY:Repeated clock
END:VEVENT
",
        );
        let starts = |uid: &str| {
            let mut starts: Vec<_> = data
                .occurrences
                .iter()
                .filter(|event| event.id.as_ref().is_some_and(|id| id.uid == uid))
                .map(|event| event.start)
                .collect();
            starts.sort();
            starts
        };
        let utc = |value: &str| Stamp::Instant(value.parse().unwrap());
        assert_eq!(
            starts("club"),
            [
                utc("2026-11-22T13:00:00Z"),
                utc("2026-11-29T16:00:00Z"),
                utc("2026-12-13T14:00:00Z"),
            ]
        );
        assert_eq!(
            starts("repeated-clock"),
            [utc("2026-11-29T05:30:00Z"), utc("2026-11-29T06:30:00Z"),]
        );
        let moved = data
            .occurrences
            .iter()
            .find(|event| event.title == "Rescheduled club")
            .unwrap();
        assert_eq!(moved.end, Some(utc("2026-11-29T17:00:00Z")));
        assert_eq!(
            moved.id.as_ref().unwrap().occurrence,
            Some(OccurrenceId::Ics(utc("2026-11-29T14:00:00Z"))),
        );
    }

    #[test]
    fn expansion_budget_covers_all_calendar_components_and_projected_days() {
        let summary = "x".repeat(24 * 1024);
        let calendar = |id| {
            format!(
                "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:{id}\nDTSTART;VALUE=DATE:20261122\nDURATION:P29D\nRRULE:FREQ=DAILY;COUNT=40\nSUMMARY:{summary}\nEND:VEVENT\nEND:VCALENDAR\n"
            )
        };
        let one = calendar("first");
        assert!(parse(one.as_bytes(), date(11, 22), date(12, 21)).is_ok());
        let several = one + &calendar("second") + &calendar("third");
        assert!(matches!(
            parse(several.as_bytes(), date(11, 22), date(12, 21)),
            Err(EXPANSION_LIMIT)
        ));
    }

    #[test]
    fn bounds_the_recurrence_engines_internal_buffer() {
        let start = parse_date("20261122T090000Z", Zone::Named(Tz::UTC)).unwrap();
        let rule = recurrence_rule(
            "FREQ=YEARLY;BYHOUR=9,10,11,12;BYMINUTE=0,15,30,45;BYSECOND=0,10,20,30,40,50",
            start,
        )
        .unwrap();
        assert_eq!(check_rule_size(&rule), Err(EXPANSION_LIMIT));
    }

    #[test]
    fn rejects_non_calendar_responses() {
        assert!(parse(b"", date(11, 22), date(12, 21)).is_err());
        assert!(parse(b"<html>Sign in</html>", date(11, 22), date(12, 21)).is_err());
    }

    #[test]
    fn reports_issue_counts_without_event_details() {
        let input = b"BEGIN:VCALENDAR
VERSION:2.0
BEGIN:VEVENT
UID:private-id
DTSTART;TZID=Unknown/Zone:20261208T233000
SUMMARY:Private event
END:VEVENT
BEGIN:VEVENT
UID:club
DTSTART;VALUE=DATE:20261208
RRULE:FREQ=unknown
SUMMARY:Club
END:VEVENT
END:VCALENDAR
";
        let data = parse(input, date(11, 22), date(12, 21)).unwrap();
        assert_eq!(
            data.issue_summary().as_deref(),
            Some("invalid recurrence frequency (1), unrecognized time zone (1)")
        );
        assert_eq!(data.events[&date(12, 8)][0].title, "Club");
    }
}
