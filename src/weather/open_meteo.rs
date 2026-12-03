use std::time::Duration;

use chrono::{DateTime, FixedOffset, TimeDelta, Utc};
use reqwest::{Client, Url, redirect::Policy};
use serde::{Deserialize, de::DeserializeOwned};

use super::{Conditions, Day, Forecast, Hour, Observation, Sky, WeatherProvider};
use crate::location::{Location, PostalCode};

const FORECAST: &str = "https://api.open-meteo.com/v1/forecast";
const GEOCODING: &str = "https://geocoding-api.open-meteo.com/v1/search";

pub struct Provider(Client);

fn client() -> Result<Client, reqwest::Error> {
    Client::builder()
        .https_only(true)
        .redirect(Policy::none())
        .timeout(Duration::from_secs(8))
        .build()
}

impl Provider {
    pub fn new() -> Result<Self, reqwest::Error> {
        client().map(Self)
    }

    pub async fn forecast(
        &self,
        location: Location,
        now: DateTime<Utc>,
    ) -> Result<Forecast, &'static str> {
        let mut url = Url::parse(FORECAST).expect("fixed forecast URL");
        url.query_pairs_mut()
            .append_pair("latitude", &location.latitude.to_string())
            .append_pair("longitude", &location.longitude.to_string())
            .append_pair("timezone", "auto")
            .append_pair("temperature_unit", "fahrenheit")
            .append_pair("timeformat", "unixtime")
            .append_pair("forecast_days", "6")
            .append_pair(
                "current",
                "temperature_2m,apparent_temperature,weather_code",
            )
            .append_pair("hourly", "temperature_2m,weather_code")
            .append_pair(
                "daily",
                "temperature_2m_min,temperature_2m_max,weather_code",
            );
        let response = get::<ForecastResponse>(&self.0, url)
            .await
            .map_err(|_| "Could not download the Open-Meteo forecast.")?;
        response.forecast(now)
    }
}

pub async fn lookup_postal_code(postal: &PostalCode) -> Result<(Location, String), &'static str> {
    let unavailable =
        "Postal-code lookup is unavailable. Try again or enter latitude and longitude.";
    let client = client().map_err(|_| unavailable)?;
    if let Some(place) = geocode(&client, postal).await.map_err(|_| unavailable)? {
        return Ok(place);
    }
    // GeoNames publishes reduced postal areas for Canada, the UK and the Netherlands.
    if let Some(area) = postal.area()
        && let Some((location, name)) = geocode(&client, &area).await.map_err(|_| unavailable)?
    {
        return Ok((location, format!("{name} (postal area)")));
    }
    Err("Postal code not found in that country. Check the code or enter latitude and longitude.")
}

async fn geocode(
    client: &Client,
    postal: &PostalCode,
) -> Result<Option<(Location, String)>, reqwest::Error> {
    let mut url = Url::parse(GEOCODING).expect("fixed geocoding URL");
    url.query_pairs_mut()
        .append_pair("name", &postal.code)
        .append_pair("countryCode", &postal.country)
        .append_pair("count", "15");
    Ok(get::<GeocodingResponse>(client, url).await?.find(postal))
}

async fn get<T: DeserializeOwned>(client: &Client, url: Url) -> Result<T, reqwest::Error> {
    client
        .get(url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
}

#[derive(Deserialize)]
struct GeocodingResponse {
    #[serde(default)]
    results: Vec<Place>,
}

impl GeocodingResponse {
    fn find(self, postal: &PostalCode) -> Option<(Location, String)> {
        self.results
            .into_iter()
            .filter(|place| place.country_code.as_deref() == Some(postal.country.as_str()))
            .filter(|place| place.postcodes.iter().any(|code| postal.matches(code)))
            .find_map(|place| {
                let location = Location::new(place.latitude, place.longitude)?;
                let mut name = place.name;
                if let Some(region) = place
                    .admin1
                    .filter(|region| !region.is_empty() && region != &name)
                {
                    name.push_str(", ");
                    name.push_str(&region);
                }
                Some((location, name))
            })
    }
}

#[derive(Deserialize)]
struct Place {
    name: String,
    admin1: Option<String>,
    country_code: Option<String>,
    latitude: f64,
    longitude: f64,
    #[serde(default)]
    postcodes: Vec<String>,
}

#[derive(Deserialize)]
struct ForecastResponse {
    timezone: String,
    utc_offset_seconds: i32,
    current: Option<Current>,
    hourly: Hourly,
    daily: Daily,
}

impl ForecastResponse {
    fn forecast(self, now: DateTime<Utc>) -> Result<Forecast, &'static str> {
        let zone = self
            .timezone
            .parse::<chrono_tz::Tz>()
            .map_err(|_| "Open-Meteo returned an unrecognized time zone.")?;
        // Open-Meteo uses this offset for the dates of its daily aggregates.
        let offset = FixedOffset::east_opt(self.utc_offset_seconds)
            .ok_or("Open-Meteo returned an invalid time-zone offset.")?;
        let today = now.with_timezone(&zone).date_naive();
        let days = self.daily.days(offset, today);
        let hours = self.hourly.hours(now);
        let observation = self.current.and_then(Current::observation);
        if days.is_empty() {
            return Err("Open-Meteo returned no daily forecast.");
        }
        Ok(Forecast {
            observation,
            hours,
            days,
            zone: Some(zone),
            provider: WeatherProvider::OpenMeteo,
        })
    }
}

#[derive(Deserialize)]
struct Current {
    time: i64,
    temperature_2m: Option<f64>,
    apparent_temperature: Option<f64>,
    weather_code: Option<u16>,
}

impl Current {
    fn observation(self) -> Option<Observation> {
        Some(Observation {
            at: DateTime::from_timestamp(self.time, 0)?.fixed_offset(),
            conditions: conditions(self.temperature_2m, self.weather_code)?,
            feels_like: temperature(self.apparent_temperature),
        })
    }
}

#[derive(Deserialize)]
struct Hourly {
    time: Vec<i64>,
    temperature_2m: Vec<Option<f64>>,
    weather_code: Vec<Option<u16>>,
}

impl Hourly {
    fn hours(self, now: DateTime<Utc>) -> Vec<Hour> {
        self.time
            .into_iter()
            .zip(self.temperature_2m)
            .zip(self.weather_code)
            .filter_map(|((start, degrees), code)| {
                let start = DateTime::from_timestamp(start, 0)?.fixed_offset();
                let end = start.checked_add_signed(TimeDelta::hours(1))?;
                (end > now).then_some(Hour {
                    start,
                    end,
                    conditions: conditions(degrees, code)?,
                })
            })
            .collect()
    }
}

#[derive(Deserialize)]
struct Daily {
    time: Vec<i64>,
    temperature_2m_min: Vec<Option<f64>>,
    temperature_2m_max: Vec<Option<f64>>,
    weather_code: Vec<Option<u16>>,
}

impl Daily {
    fn days(self, offset: FixedOffset, today: chrono::NaiveDate) -> Vec<Day> {
        self.time
            .into_iter()
            .zip(self.temperature_2m_min)
            .zip(self.temperature_2m_max)
            .zip(self.weather_code)
            .filter_map(|(((date, low), high), code)| {
                let date = DateTime::from_timestamp(date, 0)?
                    .with_timezone(&offset)
                    .date_naive();
                let low = temperature(low)?;
                let high = temperature(high)?;
                let (sky, summary) = weather_code(code);
                (date >= today && low <= high).then_some(Day {
                    date,
                    low,
                    high,
                    sky,
                    summary: summary.to_owned(),
                })
            })
            .collect()
    }
}

fn temperature(value: Option<f64>) -> Option<i16> {
    value
        .filter(|value| value.is_finite())
        .map(|value| value.round() as i16)
}

fn conditions(degrees: Option<f64>, code: Option<u16>) -> Option<Conditions> {
    Some(Conditions {
        temperature: temperature(degrees)?,
        summary: weather_code(code).1.to_owned(),
    })
}

fn weather_code(code: Option<u16>) -> (Sky, &'static str) {
    match code {
        Some(0) => (Sky::Sun, "Clear"),
        Some(1) => (Sky::PartlyCloudy, "Mostly clear"),
        Some(2) => (Sky::PartlyCloudy, "Partly cloudy"),
        Some(3) => (Sky::Cloudy, "Overcast"),
        Some(45 | 48) => (Sky::Fog, "Fog"),
        Some(51 | 53 | 55) => (Sky::Rain, "Drizzle"),
        Some(56 | 57) => (Sky::Snow, "Freezing drizzle"),
        Some(66 | 67) => (Sky::Snow, "Freezing rain"),
        Some(61 | 63 | 65) => (Sky::Rain, "Rain"),
        Some(71 | 73 | 75 | 77 | 85 | 86) => (Sky::Snow, "Snow"),
        Some(80..=82) => (Sky::Rain, "Rain showers"),
        Some(95 | 96 | 97 | 99) => (Sky::Thunder, "Thunderstorms"),
        _ => (Sky::Unknown, "Conditions unavailable"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_postal_results_by_exact_code_and_country() {
        let data = r#"{"results":[
            {"name":"Wrong country","country_code":"CA","latitude":49.0,"longitude":-70.0,"postcodes":["02108"]},
            {"name":"Wrong code","country_code":"US","latitude":41.0,"longitude":-73.0,"postcodes":["02109"]},
            {"name":"Boston","admin1":"Massachusetts","country_code":"US","latitude":42.36,"longitude":-71.06,"postcodes":["02108"]}
        ]}"#;
        let results: GeocodingResponse = serde_json::from_str(data).unwrap();
        let postal = PostalCode::parse("02108", "us").unwrap();
        assert_eq!(postal.code, "02108");
        let (location, name) = results.find(&postal).unwrap();
        assert_eq!(location.latitude, 42.36);
        assert_eq!(name, "Boston, Massachusetts");

        let results: GeocodingResponse = serde_json::from_str(data).unwrap();
        assert!(
            results
                .find(&PostalCode::parse("02107", "US").unwrap())
                .is_none()
        );
        assert!(PostalCode::parse("2108", "US").is_err());
        assert!(PostalCode::parse("02108", "USA").is_err());
    }

    #[test]
    fn normalizes_international_postal_codes_and_supports_reduced_areas() {
        let postal = PostalCode::parse(" sw1a  1aa ", " gb ").unwrap();
        assert!(postal.matches("SW1A1AA"));
        assert!(!postal.matches("SW1A"));
        assert_eq!(postal.area().unwrap().code, "SW1A");
        assert_eq!(
            PostalCode::parse("m5v2t6", "CA")
                .unwrap()
                .area()
                .unwrap()
                .code,
            "M5V"
        );
        assert_eq!(
            PostalCode::parse("1012 ab", "NL")
                .unwrap()
                .area()
                .unwrap()
                .code,
            "1012"
        );
        assert!(PostalCode::parse("1012", "NL").unwrap().area().is_none());
    }

    #[test]
    fn models_current_conditions_and_uses_the_forecast_locations_date() {
        let now: DateTime<Utc> = "2026-12-01T14:30:00Z".parse().unwrap();
        let midnight = now.timestamp() - 1800; // Midnight in Brisbane, December 2.
        let data = serde_json::json!({
            "timezone":"Australia/Brisbane",
            "utc_offset_seconds":36000,
            "current":{"time":now.timestamp(),"temperature_2m":75.6,"apparent_temperature":77.3,"weather_code":3},
            "hourly":{"time":[midnight, midnight+3600],"temperature_2m":[74.0, null],"weather_code":[2, null]},
            "daily":{"time":[midnight-86400, midnight, midnight+86400],
                     "temperature_2m_min":[65.0, 70.0, null],"temperature_2m_max":[76.0, 82.0, 83.0],
                     "weather_code":[2, 61, 95]}
        });
        let data: ForecastResponse = serde_json::from_value(data).unwrap();
        let forecast = data.forecast(now).unwrap();
        assert!(forecast.provider == WeatherProvider::OpenMeteo);
        assert_eq!(forecast.days.len(), 1);
        assert_eq!(forecast.days[0].date.to_string(), "2026-12-02");
        assert_eq!(forecast.days[0].summary, "Rain");
        let current = forecast.current(now).unwrap();
        assert!(current.estimated);
        assert_eq!(current.temperature, 76);
        assert_eq!(current.feels_like, Some(77));
        assert_eq!(current.condition, Some("Overcast"));
    }
}
