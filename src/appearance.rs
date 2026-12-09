use std::f64::consts::TAU;

use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveTime, TimeDelta, Timelike, Utc};

use serde::{Deserialize, Serialize};

use crate::location::Location;

const TWILIGHT_MINUTES: f64 = 60.0;
const HORIZON: f64 = -0.833;

#[derive(Clone, Default)]
pub struct Settings {
    pub display_mode: DisplayMode,
    pub background: Background,
    pub season: Season,
    pub lighting: Lighting,
    pub location: Option<Location>,
    pub typography: Typography,
    pub show_calendar_legend: bool,
    pub show_wall_version: bool,
    pub calendar_accent: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DisplayMode {
    #[default]
    Calendar,
    Agenda,
}

impl DisplayMode {
    pub fn other(self) -> Self {
        match self {
            Self::Calendar => Self::Agenda,
            Self::Agenda => Self::Calendar,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Calendar => "calendar",
            Self::Agenda => "agenda",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct Typography {
    pub header: FontScale,
    pub calendar: FontScale,
    pub sidebar: FontScale,
    pub school_menus: FontScale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct FontScale(u8);

impl FontScale {
    pub const MIN: u8 = 75;
    pub const MAX: u8 = 150;
    pub const STEP: u8 = 5;
    pub const DEFAULT: u8 = 100;
    pub const INVALID: &str = "Choose font scales from 75% to 150% in 5% increments.";

    pub fn factor(self) -> f32 {
        f32::from(self.0) / 100.0
    }
}

impl Default for FontScale {
    fn default() -> Self {
        Self(Self::DEFAULT)
    }
}

impl TryFrom<u8> for FontScale {
    type Error = &'static str;

    fn try_from(percent: u8) -> Result<Self, Self::Error> {
        if (Self::MIN..=Self::MAX).contains(&percent)
            && (percent - Self::MIN).is_multiple_of(Self::STEP)
        {
            Ok(Self(percent))
        } else {
            Err(Self::INVALID)
        }
    }
}

impl From<FontScale> for u8 {
    fn from(scale: FontScale) -> Self {
        scale.0
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Background {
    #[default]
    Seasonal,
    None,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Season {
    #[default]
    Automatic,
    Spring,
    Summer,
    Autumn,
    Winter,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Lighting {
    #[default]
    Automatic,
    Day,
    Twilight,
    Night,
}

pub struct Appearance {
    pub background: &'static str,
    pub season: &'static str,
    pub light: &'static str,
    pub shade: f64,
    pub warmth: f64,
}

impl Settings {
    pub fn at(&self, now: DateTime<Local>) -> Appearance {
        let (current_season, sunrise, sunset) = match now.month() {
            3..=5 => ("spring", 420.0, 1222.5),
            6..=8 => ("summer", 360.0, 1282.5),
            9..=11 => ("autumn", 420.0, 1125.0),
            _ => ("winter", 450.0, 1087.5),
        };
        let season = match self.season {
            Season::Automatic => current_season,
            Season::Spring => "spring",
            Season::Summer => "summer",
            Season::Autumn => "autumn",
            Season::Winter => "winter",
        };
        let (background, (light, shade, warmth)) = match self.background {
            Background::None => ("none", steady_light(true)),
            Background::Seasonal => {
                let lighting = match self.lighting {
                    Lighting::Automatic => self.location.map_or_else(
                        || {
                            let local_minutes = f64::from(now.num_seconds_from_midnight()) / 60.0;
                            light_at(
                                (sunrise..sunset).contains(&local_minutes),
                                [
                                    (local_minutes - sunrise, true),
                                    (local_minutes - sunset, false),
                                ],
                            )
                        },
                        |location| solar_light(now.with_timezone(&Utc), location),
                    ),
                    Lighting::Day => steady_light(true),
                    Lighting::Twilight => twilight(0.0, false),
                    Lighting::Night => steady_light(false),
                };
                ("seasonal", lighting)
            }
        };
        Appearance {
            background,
            season,
            light,
            shade,
            warmth,
        }
    }
}

type Light = (&'static str, f64, f64);

fn steady_light(day: bool) -> Light {
    if day {
        ("day", 0.12, 0.0)
    } else {
        ("night", 0.62, 0.0)
    }
}

fn light_at(day: bool, crossings: impl IntoIterator<Item = (f64, bool)>) -> Light {
    let nearest = crossings
        .into_iter()
        .filter(|(minutes, _)| minutes.abs() <= TWILIGHT_MINUTES)
        .min_by(|(a, _), (b, _)| a.abs().total_cmp(&b.abs()));
    let Some((minutes, sunrise)) = nearest else {
        return steady_light(day);
    };
    twilight(minutes / TWILIGHT_MINUTES, sunrise)
}

fn twilight(offset: f64, sunrise: bool) -> Light {
    let darkness = if sunrise {
        (1.0 - offset) / 2.0
    } else {
        (1.0 + offset) / 2.0
    };
    ("dusk", 0.12 + 0.5 * darkness, 55.0 * (1.0 - offset.abs()))
}

fn solar_light(now: DateTime<Utc>, location: Location) -> Light {
    let date = now.date_naive();
    // A date's rise or set can be on a neighboring UTC day. This also
    // keeps the twilight window intact when it crosses UTC midnight.
    let crossings = [date.pred_opt(), Some(date), date.succ_opt()]
        .into_iter()
        .flatten()
        .filter_map(|date| sunrise_and_sunset(date, location))
        .flat_map(|(rise, set)| [(rise, true), (set, false)])
        .map(|(at, rise)| ((now - at).num_seconds() as f64 / 60.0, rise));
    let hour = f64::from(now.num_seconds_from_midnight()) / 3600.0;
    let (equation, declination) = solar_terms(date, hour);
    let angle = ((hour * 60.0 + equation + 4.0 * location.longitude) / 4.0 - 180.0).to_radians();
    let latitude = location.latitude.to_radians();
    let sine =
        latitude.sin() * declination.sin() + latitude.cos() * declination.cos() * angle.cos();
    light_at(sine >= HORIZON.to_radians().sin(), crossings)
}

fn sunrise_and_sunset(
    date: NaiveDate,
    location: Location,
) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    let (equation, declination) = solar_terms(date, 12.0 - location.longitude / 15.0);
    let latitude = location.latitude.to_radians();
    let cosine = (HORIZON.to_radians().sin() - latitude.sin() * declination.sin())
        / (latitude.cos() * declination.cos());
    if !(-1.0..=1.0).contains(&cosine) {
        return None;
    }
    let minutes_from_noon = 4.0 * cosine.acos().to_degrees();
    let noon = 720.0 - 4.0 * location.longitude - equation;
    let midnight = date.and_time(NaiveTime::MIN).and_utc();
    let at = |minutes: f64| {
        midnight.checked_add_signed(TimeDelta::seconds((minutes * 60.0).round() as i64))
    };
    Some((at(noon - minutes_from_noon)?, at(noon + minutes_from_noon)?))
}

// The same NOAA approximation used by LAD. Equation of time is in minutes
// and solar declination is in radians.
// https://gml.noaa.gov/grad/solcalc/solareqns.PDF
fn solar_terms(date: NaiveDate, hour: f64) -> (f64, f64) {
    let year_length = if NaiveDate::from_ymd_opt(date.year(), 2, 29).is_some() {
        366.0
    } else {
        365.0
    };
    let gamma = TAU / year_length * (f64::from(date.ordinal0()) + (hour - 12.0) / 24.0);
    let (sin, cos) = gamma.sin_cos();
    let (sin2, cos2) = (2.0 * gamma).sin_cos();
    let (sin3, cos3) = (3.0 * gamma).sin_cos();
    let equation =
        229.18 * (0.000075 + 0.001868 * cos - 0.032077 * sin - 0.014615 * cos2 - 0.040849 * sin2);
    let declination = 0.006918 - 0.399912 * cos + 0.070257 * sin - 0.006758 * cos2
        + 0.000907 * sin2
        - 0.002697 * cos3
        + 0.00148 * sin3;
    (equation, declination)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn twilight_spans_an_hour_on_each_side_of_sunrise_and_sunset() {
        let date = NaiveDate::from_ymd_opt(2026, 10, 20).unwrap();
        let location = "0,0".parse().unwrap();
        let (rise, set) = sunrise_and_sunset(date, location).unwrap();
        // At the equator and prime meridian, daylight spans roughly 06:00 to 18:00 UTC.
        let near = |hour, minute| Utc.with_ymd_and_hms(2026, 10, 20, hour, minute, 0).unwrap();
        assert!((rise - near(6, 0)).num_minutes().abs() <= 30);
        assert!((set - near(18, 0)).num_minutes().abs() <= 30);

        let at = |event, minutes| solar_light(event + TimeDelta::minutes(minutes), location);
        for (event, before, after) in [(rise, "night", "day"), (set, "day", "night")] {
            assert_eq!(at(event, -61).0, before);
            assert_eq!(at(event, -60).0, "dusk");
            assert_eq!(at(event, 0).0, "dusk");
            assert_eq!(at(event, 60).0, "dusk");
            assert_eq!(at(event, 61).0, after);
            assert!(at(event, 0).2 > at(event, 30).2);
        }
        assert!(at(rise, -30).1 > at(rise, 30).1);
        assert!(at(set, -30).1 < at(set, 30).1);
    }

    #[test]
    fn handles_polar_light_and_sunrise_on_an_adjacent_utc_date() {
        let polar = "80,0".parse().unwrap();
        let noon = |month| Utc.with_ymd_and_hms(2026, month, 21, 12, 0, 0).unwrap();
        assert_eq!(solar_light(noon(6), polar).0, "day");
        assert_eq!(solar_light(noon(12), polar).0, "night");

        let auckland = "-36.85,174.76".parse().unwrap();
        let date = NaiveDate::from_ymd_opt(2026, 10, 20).unwrap();
        let rise = sunrise_and_sunset(date, auckland).unwrap().0;
        assert_eq!(Some(rise.date_naive()), date.pred_opt());
        assert_eq!(solar_light(rise, auckland).0, "dusk");
    }

    #[test]
    fn the_seasonal_schedule_works_without_location_data() {
        let settings = Settings::default();
        for (month, season) in [(2, "winter"), (4, "spring"), (7, "summer"), (11, "autumn")] {
            let now = Local.with_ymd_and_hms(2026, month, 24, 12, 0, 0).unwrap();
            let appearance = settings.at(now);
            assert_eq!((appearance.season, appearance.light), (season, "day"));
        }
        let local = |hour| Local.with_ymd_and_hms(2026, 11, 24, hour, 0, 0).unwrap();
        assert_eq!(settings.at(local(19)).light, "dusk");
        assert_eq!(settings.at(local(21)).light, "night");
    }

    #[test]
    fn manual_season_and_lighting_are_independent() {
        let local = |hour| Local.with_ymd_and_hms(2026, 7, 24, hour, 0, 0).unwrap();
        let winter = Settings {
            season: Season::Winter,
            ..Settings::default()
        };
        let summer_evening = winter.at(local(20));
        assert_eq!(
            (summer_evening.season, summer_evening.light),
            ("winter", "day")
        );

        for (lighting, expected) in [
            (Lighting::Day, "day"),
            (Lighting::Twilight, "dusk"),
            (Lighting::Night, "night"),
        ] {
            let settings = Settings {
                lighting,
                ..Settings::default()
            };
            for hour in [0, 12] {
                let appearance = settings.at(local(hour));
                assert_eq!((appearance.season, appearance.light), ("summer", expected));
            }
        }
    }
}
