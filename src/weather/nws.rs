use std::{collections::BTreeMap, time::Duration};

use chrono::{DateTime, FixedOffset, Utc};
use reqwest::{Client, StatusCode, Url, header::ACCEPT, redirect::Policy};
use serde::{Deserialize, de::DeserializeOwned};

use super::{Conditions, Day, Forecast, Hour, Location, Observation, Sky, is_fresh};

pub struct Provider(Client);

enum FetchError {
    InvalidEndpoint,
    Request(reqwest::Error),
    Status(StatusCode),
    InvalidResponse,
}

impl FetchError {
    fn report(self, operation: &str) {
        match self {
            Self::InvalidEndpoint => {
                eprintln!("RustyWall: NWS {operation} used an invalid endpoint.");
            }
            Self::Request(error) => {
                eprintln!(
                    "RustyWall: NWS {operation} request failed ({:?}).",
                    error.without_url()
                );
            }
            Self::Status(status) => {
                eprintln!("RustyWall: NWS {operation} returned HTTP {status}.");
            }
            Self::InvalidResponse => {
                eprintln!("RustyWall: NWS {operation} returned an unexpected response.");
            }
        }
    }
}

impl Provider {
    pub fn new(user_agent: &str) -> Result<Self, reqwest::Error> {
        Client::builder()
            .user_agent(user_agent)
            .https_only(true)
            .redirect(Policy::none())
            .timeout(Duration::from_secs(8))
            .build()
            .map(Self)
    }

    pub async fn forecast(
        &self,
        location: Location,
        now: DateTime<Utc>,
    ) -> Result<Forecast, &'static str> {
        let points = format!(
            "https://api.weather.gov/points/{:.4},{:.4}",
            location.latitude, location.longitude
        );
        let points = self
            .get::<Envelope<Points>>(&points)
            .await
            .map_err(|error| {
                error.report("forecast location");
                "Could not retrieve an NWS forecast for this location."
            })?
            .properties;
        let (hourly, daily, reading) = tokio::join!(
            self.get::<Envelope<Periods>>(&points.forecast_hourly),
            self.get::<Envelope<Periods>>(&points.forecast),
            self.observation(points.observation_stations.as_deref(), now),
        );

        let mut hours: Vec<_> = hourly
            .map_err(|error| {
                error.report("hourly forecast");
                "Could not retrieve the NWS hourly forecast."
            })?
            .properties
            .periods
            .into_iter()
            .filter_map(Period::hour)
            .collect();
        hours.sort_unstable_by_key(|hour| hour.start);
        hours.retain(|hour| hour.end > now);
        let days = daily_forecast(
            daily
                .map_err(|error| {
                    error.report("daily forecast");
                    "Could not retrieve the NWS daily forecast."
                })?
                .properties
                .periods,
        );

        let observation = reading.and_then(|reading| reading.observation(now));
        let mut forecast = Forecast {
            observation,
            hours,
            days,
            zone: points.time_zone.parse().ok(),
            provider: super::WeatherProvider::Nws,
        };
        let today = forecast.today(now);
        forecast.days.retain(|day| day.date >= today);
        if forecast.hours.is_empty() || forecast.days.is_empty() {
            return Err("NWS returned no upcoming forecast periods.");
        }
        Ok(forecast)
    }

    async fn observation(&self, stations: Option<&str>, now: DateTime<Utc>) -> Option<Reading> {
        let stations = self.get::<Stations>(stations?).await.ok()?;
        for station in stations.features.into_iter().take(3) {
            let url = format!("{}/observations/latest", station.id.trim_end_matches('/'));
            if let Ok(reading) = self
                .get::<Envelope<Reading>>(&url)
                .await
                .map(|result| result.properties)
                && reading.observation(now).is_some()
            {
                return Some(reading);
            }
        }
        None
    }

    async fn get<T: DeserializeOwned>(&self, url: &str) -> Result<T, FetchError> {
        let url = Url::parse(url).map_err(|_| FetchError::InvalidEndpoint)?;
        if url.scheme() != "https"
            || url.host_str() != Some("api.weather.gov")
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(FetchError::InvalidEndpoint);
        }
        let response = self
            .0
            .get(url)
            .header(ACCEPT, "application/geo+json")
            .send()
            .await
            .map_err(FetchError::Request)?;
        let status = response.status();
        if !status.is_success() {
            // error_for_status ignores redirects, which this client deliberately rejects.
            return Err(FetchError::Status(status));
        }
        response
            .json()
            .await
            .map_err(|_| FetchError::InvalidResponse)
    }
}

#[derive(Deserialize)]
struct Envelope<T> {
    properties: T,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Points {
    forecast: String,
    forecast_hourly: String,
    observation_stations: Option<String>,
    #[serde(default)]
    time_zone: String,
}

#[derive(Deserialize)]
struct Periods {
    periods: Vec<Period>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Period {
    start_time: String,
    end_time: String,
    is_daytime: bool,
    temperature: Option<i16>,
    temperature_unit: String,
    short_forecast: String,
}

impl Period {
    fn fahrenheit(&self) -> Option<i16> {
        let temperature = self.temperature?;
        match self.temperature_unit.as_str() {
            "F" => Some(temperature),
            "C" => Some(fahrenheit(f64::from(temperature)).round() as i16),
            _ => None,
        }
    }

    fn hour(self) -> Option<Hour> {
        let start = DateTime::parse_from_rfc3339(&self.start_time).ok()?;
        let end = DateTime::parse_from_rfc3339(&self.end_time).ok()?;
        if start >= end {
            return None;
        }
        Some(Hour {
            start,
            end,
            conditions: Conditions {
                temperature: self.fahrenheit()?,
                summary: self.short_forecast,
            },
        })
    }
}

fn daily_forecast(periods: Vec<Period>) -> Vec<Day> {
    let mut pairs = BTreeMap::new();
    for period in periods {
        let Ok(start) = DateTime::parse_from_rfc3339(&period.start_time) else {
            continue;
        };
        let Some(temperature) = period.fahrenheit() else {
            continue;
        };
        let (high, low) = pairs.entry(start.date_naive()).or_insert((None, None));
        if period.is_daytime {
            *high = Some((temperature, period.short_forecast));
        } else {
            *low = Some(temperature);
        }
    }
    pairs
        .into_iter()
        .filter_map(|(date, (high, low))| {
            let (high, summary) = high?;
            Some(Day {
                date,
                high,
                low: low?,
                sky: Sky::from_summary(&summary),
                summary,
            })
        })
        .collect()
}

#[derive(Deserialize)]
struct Stations {
    features: Vec<Station>,
}

#[derive(Deserialize)]
struct Station {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reading {
    timestamp: String,
    temperature: Measurement,
    text_description: Option<String>,
    wind_chill: Option<Measurement>,
    heat_index: Option<Measurement>,
    wind_speed: Option<Measurement>,
    relative_humidity: Option<Measurement>,
}

impl Reading {
    fn observation(&self, now: DateTime<Utc>) -> Option<Observation> {
        let at: DateTime<FixedOffset> = DateTime::parse_from_rfc3339(&self.timestamp).ok()?;
        let temperature = self.temperature.fahrenheit()?;
        if !is_fresh(at, now) {
            return None;
        }
        let summary = self.text_description.as_deref().unwrap_or_default();
        Some(Observation {
            at,
            conditions: Conditions {
                temperature: temperature.round() as i16,
                summary: summary.to_owned(),
            },
            feels_like: self
                .feels_like(temperature)
                .map(|value| value.round() as i16),
        })
    }

    fn feels_like(&self, temperature: f64) -> Option<f64> {
        if temperature <= 50.0 {
            return self
                .wind_chill
                .as_ref()
                .and_then(Measurement::fahrenheit)
                .or_else(|| {
                    let wind = self.wind_speed.as_ref()?.miles_per_hour()?;
                    Some(wind_chill(temperature, wind))
                });
        }

        self.heat_index
            .as_ref()
            .and_then(Measurement::fahrenheit)
            .or_else(|| {
                let humidity = self.relative_humidity.as_ref()?.percentage()?;
                Some(heat_index(temperature, humidity))
            })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Measurement {
    value: Option<f64>,
    unit_code: String,
}

impl Measurement {
    fn fahrenheit(&self) -> Option<f64> {
        let value = self.value.filter(|value| value.is_finite())?;
        match self.unit_code.as_str() {
            "wmoUnit:degC" => Some(fahrenheit(value)),
            "wmoUnit:degF" => Some(value),
            _ => None,
        }
    }

    fn miles_per_hour(&self) -> Option<f64> {
        let value = self
            .value
            .filter(|value| value.is_finite() && *value >= 0.0)?;
        match self.unit_code.as_str() {
            "wmoUnit:km_h-1" => Some(value / 1.609_344),
            "wmoUnit:m_s-1" => Some(value * 2.236_936),
            "wmoUnit:mi_h-1" => Some(value),
            _ => None,
        }
    }

    fn percentage(&self) -> Option<f64> {
        self.value
            .filter(|value| self.unit_code == "wmoUnit:percent" && (0.0..=100.0).contains(value))
    }
}

fn fahrenheit(celsius: f64) -> f64 {
    celsius.mul_add(1.8, 32.0)
}

// https://www.weather.gov/safety/cold-faqs
fn wind_chill(temperature: f64, wind_mph: f64) -> f64 {
    if wind_mph <= 3.0 {
        return temperature;
    }
    let wind_factor = wind_mph.powf(0.16);
    35.74 + 0.6215 * temperature - 35.75 * wind_factor + 0.4275 * temperature * wind_factor
}

// https://www.wpc.ncep.noaa.gov/html/heatindex_equation.shtml
fn heat_index(temperature: f64, humidity: f64) -> f64 {
    let simple = 0.5 * (temperature + 61.0 + 1.2 * (temperature - 68.0) + 0.094 * humidity);
    let average = (simple + temperature) / 2.0;
    if average < 80.0 {
        return average;
    }
    let t2 = temperature * temperature;
    let r2 = humidity * humidity;
    let index = -42.379 + 2.049_015_23 * temperature + 10.143_331_27 * humidity
        - 0.224_755_41 * temperature * humidity
        - 0.006_837_83 * t2
        - 0.054_817_17 * r2
        + 0.001_228_74 * t2 * humidity
        + 0.000_852_82 * temperature * r2
        - 0.000_001_99 * t2 * r2;
    if humidity < 13.0 && (80.0..=112.0).contains(&temperature) {
        return index
            - (13.0 - humidity) / 4.0 * ((17.0 - (temperature - 95.0).abs()) / 17.0).sqrt();
    }
    if humidity > 85.0 && (80.0..=87.0).contains(&temperature) {
        return index + (humidity - 85.0) / 10.0 * (87.0 - temperature) / 5.0;
    }
    index
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_daytime_high_with_the_following_night_by_local_date() {
        let period = |start: &str, is_daytime, temperature| Period {
            start_time: start.to_owned(),
            end_time: String::new(),
            is_daytime,
            temperature: Some(temperature),
            temperature_unit: "F".to_owned(),
            short_forecast: "Snow".to_owned(),
        };
        let forecast = daily_forecast(vec![
            period("2026-11-24T18:00:00-05:00", false, 25),
            period("2026-11-25T06:00:00-05:00", true, 40),
            period("2026-11-25T18:00:00-05:00", false, 21),
            period("2026-11-26T06:00:00-05:00", true, 38),
        ]);
        assert_eq!(forecast.len(), 1);
        assert_eq!(forecast[0].date.to_string(), "2026-11-25");
        assert_eq!((forecast[0].high, forecast[0].low), (40, 21));
    }

    #[test]
    fn accepts_only_valid_forecast_coordinates() {
        assert!("42.33, -83.05".parse::<Location>().is_ok());
        assert!("NaN,-83.05".parse::<Location>().is_err());
        assert!("93,0".parse::<Location>().is_err());
    }

    #[tokio::test]
    async fn reads_nws_station_observation_json_in_fahrenheit() {
        let response = reqwest::Response::from(axum::http::Response::new(
            r#"{"properties":{"timestamp":"2026-11-24T12:55:00Z","textDescription":"Mostly Cloudy","temperature":{"value":-0.6,"unitCode":"wmoUnit:degC"}}}"#,
        ));
        let reading = response
            .json::<Envelope<Reading>>()
            .await
            .unwrap()
            .properties;
        let now = DateTime::parse_from_rfc3339("2026-11-24T13:00:00Z")
            .unwrap()
            .to_utc();
        let observation = reading.observation(now).unwrap();
        assert_eq!(observation.conditions.temperature, 31);
        assert_eq!(observation.conditions.summary, "Mostly Cloudy");
    }

    #[tokio::test]
    async fn blank_station_conditions_can_still_supply_wind_chill() {
        let response = reqwest::Response::from(axum::http::Response::new(
            r#"{"properties":{"timestamp":"2026-11-24T12:55:00Z","textDescription":null,"temperature":{"value":30,"unitCode":"wmoUnit:degF"},"windChill":{"value":null,"unitCode":"wmoUnit:degC"},"windSpeed":{"value":16.09344,"unitCode":"wmoUnit:km_h-1"}}}"#,
        ));
        let reading = response
            .json::<Envelope<Reading>>()
            .await
            .unwrap()
            .properties;
        let now = DateTime::parse_from_rfc3339("2026-11-24T13:00:00Z")
            .unwrap()
            .to_utc();
        let observation = reading.observation(now).unwrap();
        assert!(observation.conditions.summary.is_empty());
        assert_eq!(observation.conditions.temperature, 30);
        assert_eq!(observation.feels_like, Some(21));
    }

    #[test]
    fn uses_reported_apparent_temperature_before_calculating_an_index() {
        let mut reading = Reading {
            timestamp: String::new(),
            temperature: Measurement {
                value: Some(90.0),
                unit_code: "wmoUnit:degF".to_owned(),
            },
            text_description: None,
            wind_chill: None,
            heat_index: Some(Measurement {
                value: Some(103.0),
                unit_code: "wmoUnit:degF".to_owned(),
            }),
            wind_speed: None,
            relative_humidity: Some(Measurement {
                value: Some(70.0),
                unit_code: "wmoUnit:percent".to_owned(),
            }),
        };
        assert_eq!(reading.feels_like(90.0), Some(103.0));
        reading.heat_index = None;
        assert_eq!(reading.feels_like(90.0).map(f64::round), Some(106.0));
        reading.relative_humidity = None;
        assert_eq!(reading.feels_like(90.0), None);
    }
}
