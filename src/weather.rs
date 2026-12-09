mod nws;
mod open_meteo;

pub use open_meteo::lookup_postal_code;

use std::{sync::Arc, time::Duration};

use chrono::{DateTime, Days, FixedOffset, Local, NaiveDate, TimeDelta, Timelike, Utc};
use tokio::sync::watch;

use crate::{
    location::Location,
    refresh::StartupRetries,
    settings::{Weather, WeatherMode, WeatherProvider},
};

#[derive(Clone, Default)]
pub enum Snapshot {
    #[default]
    Unavailable,
    Loading,
    Failed(&'static str),
    Fixture,
    Ready {
        forecast: Arc<Forecast>,
        stale: bool,
    },
}

impl Snapshot {
    fn update(&mut self, forecast: Result<Forecast, &'static str>, now: DateTime<Utc>) {
        match forecast {
            Ok(mut forecast) => {
                let today = forecast.today(now);
                // NWS can stop publishing the daytime period before the date changes.
                if let Self::Ready { forecast: last, .. } = self
                    && !forecast.days.iter().any(|day| day.date == today)
                    && let Some(day) = last.days.iter().find(|day| day.date == today)
                {
                    forecast.days.insert(0, day.clone());
                }
                *self = Self::Ready {
                    forecast: Arc::new(forecast),
                    stale: false,
                };
            }
            Err(reason) => {
                if let Self::Ready { stale, .. } = self {
                    *stale = true;
                } else {
                    *self = Self::Failed(reason);
                }
            }
        }
    }
}

pub fn start(settings: &Weather, cached: Option<Snapshot>) -> watch::Receiver<Snapshot> {
    let snapshot = match settings.mode {
        WeatherMode::Off => Snapshot::Unavailable,
        WeatherMode::Fixture => Snapshot::Fixture,
        WeatherMode::Forecast if settings.location.is_none() => {
            Snapshot::Failed("Set a location for live weather.")
        }
        WeatherMode::Forecast => match cached {
            Some(Snapshot::Ready { forecast, .. }) => Snapshot::Ready {
                forecast,
                stale: true,
            },
            _ => Snapshot::Loading,
        },
    };
    let (sender, receiver) = watch::channel(snapshot);
    if settings.mode == WeatherMode::Forecast
        && let Some(location) = settings.location
    {
        let user_agent = settings
            .user_agent
            .clone()
            .unwrap_or_else(|| concat!("RustyWall/", env!("CARGO_PKG_VERSION")).to_owned());
        tokio::spawn(refresh(sender, location, settings.provider, user_agent));
    }
    receiver
}

enum Provider {
    Nws(nws::Provider),
    OpenMeteo(open_meteo::Provider),
}

async fn refresh(
    sender: watch::Sender<Snapshot>,
    location: Location,
    source: WeatherProvider,
    user_agent: String,
) {
    let provider = match source {
        WeatherProvider::Nws => nws::Provider::new(&user_agent).map(Provider::Nws),
        WeatherProvider::OpenMeteo => open_meteo::Provider::new().map(Provider::OpenMeteo),
    };
    let Ok(provider) = provider else {
        sender.send_modify(|snapshot| {
            snapshot.update(
                Err("Could not initialize the weather provider."),
                Utc::now(),
            )
        });
        return;
    };
    let mut startup = StartupRetries::new();
    while !sender.is_closed() {
        let now = Utc::now();
        let update = match &provider {
            Provider::Nws(provider) => provider.forecast(location, now).await,
            Provider::OpenMeteo(provider) => provider.forecast(location, now).await,
        };
        if let Err(reason) = update {
            eprintln!("RustyWall: weather refresh failed ({reason}).");
        }
        let delay = startup.next_delay(update.is_err(), Duration::from_secs(20 * 60));
        sender.send_modify(|snapshot| snapshot.update(update, now));
        tokio::select! {
            _ = sender.closed() => break,
            _ = tokio::time::sleep(delay) => {},
        }
    }
}

pub struct Forecast {
    observation: Option<Observation>,
    hours: Vec<Hour>,
    pub days: Vec<Day>,
    zone: Option<chrono_tz::Tz>,
    pub provider: WeatherProvider,
}

pub struct Conditions {
    pub temperature: i16,
    pub summary: String,
}

pub struct CurrentConditions<'a> {
    pub temperature: i16,
    pub condition: Option<&'a str>,
    pub feels_like: Option<i16>,
    pub estimated: bool,
}

struct Observation {
    at: DateTime<FixedOffset>,
    conditions: Conditions,
    feels_like: Option<i16>,
}

struct Hour {
    start: DateTime<FixedOffset>,
    end: DateTime<FixedOffset>,
    conditions: Conditions,
}

#[derive(Clone)]
pub struct Day {
    pub date: NaiveDate,
    pub high: i16,
    pub low: i16,
    pub sky: Sky,
    pub summary: String,
}

#[derive(Clone, Copy)]
pub enum Sky {
    Sun,
    PartlyCloudy,
    Cloudy,
    Rain,
    Snow,
    Thunder,
    Fog,
    Wind,
    Unknown,
}

impl Sky {
    pub(crate) fn from_summary(summary: &str) -> Self {
        let summary = summary.to_ascii_lowercase();
        let has = |terms: &[&str]| terms.iter().any(|term| summary.contains(term));
        if has(&["thunder"]) {
            Self::Thunder
        } else if has(&["snow", "flurr", "sleet", "ice", "freezing"]) {
            Self::Snow
        } else if has(&["rain", "showers", "drizzle"]) {
            Self::Rain
        } else if has(&["fog", "mist", "haze", "smoke"]) {
            Self::Fog
        } else if has(&[
            "partly",
            "mostly sunny",
            "mostly clear",
            "few clouds",
            "scattered",
        ]) {
            Self::PartlyCloudy
        } else if has(&["cloud", "overcast"]) {
            Self::Cloudy
        } else if has(&["clear", "sunny", "fair"]) {
            Self::Sun
        } else if has(&["wind", "breez"]) {
            Self::Wind
        } else {
            Self::Unknown
        }
    }
}

impl Forecast {
    pub fn current(&self, now: DateTime<Utc>) -> Option<CurrentConditions<'_>> {
        let observation = self
            .observation
            .as_ref()
            .filter(|observation| is_fresh(observation.at, now));
        let observed = observation.map(|observation| &observation.conditions);
        let hourly = active_hour(&self.hours, now).map(|hour| &hour.conditions);
        let temperature = observed.or(hourly)?.temperature;
        let condition = observed
            .into_iter()
            .chain(hourly)
            .map(|conditions| conditions.summary.trim())
            .find(|summary| !summary.is_empty());
        Some(CurrentConditions {
            temperature,
            condition,
            feels_like: observation.and_then(|observation| observation.feels_like),
            estimated: observation.is_none() || self.provider == WeatherProvider::OpenMeteo,
        })
    }

    pub fn today(&self, now: DateTime<Utc>) -> NaiveDate {
        match self.zone {
            Some(zone) => now.with_timezone(&zone).date_naive(),
            None => now.with_timezone(&Local).date_naive(),
        }
    }

    pub fn fixture(now: DateTime<Local>) -> Self {
        let now = now.fixed_offset();
        let start = now - TimeDelta::seconds(i64::from(now.minute() * 60 + now.second()));
        let conditions = |temperature, summary: &str| Conditions {
            temperature,
            summary: summary.to_owned(),
        };
        let hours = [
            (31, "Mostly cloudy"),
            (33, "Mostly cloudy"),
            (35, "Partly cloudy"),
            (36, "Sunny"),
            (37, "Partly cloudy"),
            (36, "Partly cloudy"),
            (35, "Mostly cloudy"),
            (34, "Cloudy"),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (temperature, summary))| {
            let start = start + TimeDelta::hours(i as i64);
            Hour {
                start,
                end: start + TimeDelta::hours(1),
                conditions: conditions(temperature, summary),
            }
        })
        .collect();
        let days = [
            (38, 24, "Mostly cloudy", Sky::Cloudy),
            (37, 25, "Partly cloudy", Sky::PartlyCloudy),
            (40, 31, "Cloudy", Sky::Cloudy),
            (43, 34, "Rain", Sky::Rain),
            (39, 30, "Sunny", Sky::Sun),
            (34, 24, "Snow", Sky::Snow),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (high, low, summary, sky))| Day {
            date: now.date_naive() + Days::new(i as u64),
            high,
            low,
            sky,
            summary: summary.to_owned(),
        })
        .collect();

        Self {
            observation: Some(Observation {
                at: now,
                conditions: conditions(31, "Mostly cloudy"),
                feels_like: Some(26),
            }),
            hours,
            days,
            zone: None,
            provider: WeatherProvider::Nws,
        }
    }
}

fn active_hour(hours: &[Hour], now: DateTime<Utc>) -> Option<&Hour> {
    hours
        .iter()
        .find(|hour| hour.start <= now && now < hour.end)
}

fn is_fresh(at: DateTime<FixedOffset>, now: DateTime<Utc>) -> bool {
    (-60..=7200).contains(&now.signed_duration_since(at).num_seconds())
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[test]
    fn outages_keep_the_last_successful_forecast_and_expired_observations_drop_out() {
        let local = Local::now();
        let now = local.with_timezone(&Utc);
        let mut snapshot = Snapshot::Unavailable;
        snapshot.update(Err("forecast unavailable"), now);
        assert!(matches!(snapshot, Snapshot::Failed("forecast unavailable")));

        snapshot.update(Ok(Forecast::fixture(local)), now);
        snapshot.update(Err("forecast unavailable"), now);
        let Snapshot::Ready {
            forecast,
            stale: true,
        } = &snapshot
        else {
            panic!("expected a cached forecast");
        };
        let observed = forecast.current(now).unwrap();
        assert_eq!(observed.temperature, 31);
        assert!(!observed.estimated);
        assert_eq!(observed.feels_like, Some(26));
        let estimate = forecast.current(now + TimeDelta::hours(3)).unwrap();
        assert!(estimate.estimated);
        assert_eq!(estimate.feels_like, None);
        assert!(forecast.current(now + TimeDelta::hours(8)).is_none());

        snapshot.update(Ok(Forecast::fixture(local)), now);
        assert!(matches!(snapshot, Snapshot::Ready { stale: false, .. }));
    }

    #[test]
    fn keeps_the_same_date_range_when_a_provider_drops_today() {
        let local = Local.with_ymd_and_hms(2026, 11, 24, 21, 0, 0).unwrap();
        let now = local.with_timezone(&Utc);
        let today = local.date_naive();
        let mut snapshot = Snapshot::Unavailable;
        snapshot.update(Ok(Forecast::fixture(local)), now);

        let mut late = Forecast::fixture(local);
        late.days.remove(0);
        snapshot.update(Ok(late), now);
        let Snapshot::Ready { forecast, .. } = &snapshot else {
            panic!("expected an updated forecast");
        };
        let day = &forecast.days[0];
        assert_eq!((day.date, day.low, day.high), (today, 24, 38));

        let tomorrow = local + Days::new(1);
        let mut later = Forecast::fixture(tomorrow);
        later.days.remove(0);
        snapshot.update(Ok(later), tomorrow.with_timezone(&Utc));
        let Snapshot::Ready { forecast, .. } = &snapshot else {
            panic!("expected an updated forecast");
        };
        let day = &forecast.days[0];
        assert_eq!(
            (day.date, day.low, day.high),
            (tomorrow.date_naive(), 25, 37)
        );
    }

    #[test]
    fn a_blank_observation_uses_the_current_forecast_description() {
        let local = Local::now();
        let now = local.with_timezone(&Utc);
        let mut forecast = Forecast::fixture(local);
        let observation = forecast.observation.as_mut().unwrap();
        observation.conditions.summary = "  ".into();
        observation.conditions.temperature = 32;

        let current = forecast.current(now).unwrap();
        assert_eq!(current.temperature, 32);
        assert_eq!(current.condition, Some("Mostly cloudy"));
        assert_eq!(current.feels_like, Some(26));

        forecast.hours.clear();
        assert!(forecast.current(now).unwrap().condition.is_none());
    }
}
