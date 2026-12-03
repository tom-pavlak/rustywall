use chrono::{Datelike, FixedOffset, NaiveDateTime, TimeZone};
use ical::parser::ical::component::IcalTimeZone;
use rrule::{RRuleSet, Tz};

use super::{ImportBudget, check_rule_size, parse_local, properties_value};

pub(super) struct FeedZone {
    transitions: Vec<Transition>,
}

struct Transition {
    utc: NaiveDateTime,
    effective_local: NaiveDateTime,
    before: FixedOffset,
    after: FixedOffset,
}

impl FeedZone {
    pub(super) fn parse(
        definition: &IcalTimeZone,
        budget: &mut ImportBudget,
    ) -> Result<Option<Self>, &'static str> {
        let mut transitions = Vec::new();
        for observance in &definition.transitions {
            let value = |name| properties_value(&observance.properties, name);
            let Some(start) = value("DTSTART").and_then(parse_local) else {
                return Ok(None);
            };
            let Some((before, after)) = value("TZOFFSETFROM")
                .and_then(offset)
                .zip(value("TZOFFSETTO").and_then(offset))
            else {
                return Ok(None);
            };
            let mut add = |local: NaiveDateTime| -> Result<(), &'static str> {
                ImportBudget::spend(&mut budget.iterations, 1)?;
                let utc = local - before;
                // Repeated and skipped clock times both use the pre-transition offset.
                let effective_local = local.max(utc + after);
                transitions.push(Transition {
                    utc,
                    effective_local,
                    before,
                    after,
                });
                Ok(())
            };
            add(start)?;
            for property in &observance.properties {
                let Some(value) = property.value.as_deref() else {
                    continue;
                };
                if property.name.eq_ignore_ascii_case("RDATE") {
                    for date in value.split(',') {
                        let Some(date) = parse_local(date) else {
                            return Ok(None);
                        };
                        add(date)?;
                    }
                } else if property.name.eq_ignore_ascii_case("RRULE") {
                    let start = Tz::UTC.from_utc_datetime(&start);
                    let localized;
                    let value = if let Some(until) = super::utc_until(value) {
                        localized = super::localize_until(value, until.naive_utc() + before);
                        &localized
                    } else {
                        value
                    };
                    let Ok(rule) = value
                        .parse::<rrule::RRule<rrule::Unvalidated>>()
                        .and_then(|rule| rule.validate(start))
                    else {
                        return Ok(None);
                    };
                    check_rule_size(&rule)?;
                    for date in &RRuleSet::new(start).rrule(rule).limit() {
                        if date.year() > 9999 {
                            break;
                        }
                        add(date.naive_utc())?;
                    }
                }
            }
        }
        transitions.sort_unstable_by_key(|transition| transition.utc);
        transitions.dedup_by_key(|transition| transition.utc);
        if transitions.is_empty()
            || !transitions.is_sorted_by_key(|transition| transition.effective_local)
        {
            return Ok(None);
        }
        Ok(Some(Self { transitions }))
    }

    pub(super) fn to_utc(&self, local: NaiveDateTime) -> NaiveDateTime {
        local - self.offset_at(|transition| transition.effective_local <= local)
    }

    pub(super) fn to_local(&self, utc: NaiveDateTime) -> NaiveDateTime {
        utc + self.offset_at(|transition| transition.utc <= utc)
    }

    fn offset_at(&self, before: impl FnMut(&Transition) -> bool) -> FixedOffset {
        let index = self.transitions.partition_point(before);
        if index == 0 {
            self.transitions[0].before
        } else {
            self.transitions[index - 1].after
        }
    }
}

fn offset(value: &str) -> Option<FixedOffset> {
    let (sign, digits) = match value.as_bytes().first()? {
        b'+' => (1, value.get(1..)?),
        b'-' => (-1, value.get(1..)?),
        _ => return None,
    };
    if !matches!(digits.len(), 4 | 6) || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let hours: i32 = digits[..2].parse().ok()?;
    let minutes: i32 = digits[2..4].parse().ok()?;
    let seconds: i32 = if digits.len() == 6 {
        digits[4..].parse().ok()?
    } else {
        0
    };
    if minutes >= 60 || seconds >= 60 {
        return None;
    }
    FixedOffset::east_opt(sign * (hours * 3600 + minutes * 60 + seconds))
}
