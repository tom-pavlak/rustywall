use std::{
    collections::{BTreeMap, HashSet},
    fmt,
    sync::Arc,
};

use chrono::{DateTime, Utc};
use reqwest::{Client, Response, StatusCode, Url};
use serde::{Deserialize, de::DeserializeOwned};

use crate::{calendar::Stamp, settings};

use super::oauth;

const BASE: &str = "https://www.googleapis.com/calendar/v3/";
const EVENT_FIELDS: &str = "id,iCalUID,summary,start,end,endTimeUnspecified,recurrence,recurringEventId,originalStartTime,status,colorId";

#[derive(Clone)]
pub struct Google {
    client: Client,
    auth: Arc<Auth>,
}

enum Auth {
    Manual(String),
    OAuth(oauth::Refresh),
}

#[derive(Debug)]
pub enum Error {
    Status(StatusCode),
    Transport,
    Response,
    Pagination,
    OAuth(oauth::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Status(StatusCode::UNAUTHORIZED) => {
                out.write_str("HTTP 401. The Google access token is expired or invalid.")
            }
            Self::Status(StatusCode::FORBIDDEN) => {
                out.write_str("HTTP 403, check the token's Calendar read scopes and access")
            }
            Self::Status(code) => write!(out, "HTTP {code}"),
            Self::Transport => out.write_str("could not connect to the Google Calendar API"),
            Self::Response => out.write_str("unexpected Google Calendar API response"),
            Self::Pagination => out.write_str("Google Calendar API repeated a page token"),
            Self::OAuth(error) => error.fmt(out),
        }
    }
}

impl Google {
    pub fn configured(settings: &settings::Google) -> Result<Option<Self>, Error> {
        let auth = if let Some(connection) = &settings.oauth {
            Auth::OAuth(oauth::Refresh::new(connection.clone()))
        } else if let Some(token) = &settings.token {
            Auth::Manual(token.clone())
        } else {
            return Ok(None);
        };
        let client = oauth::http_client().map_err(|_| Error::Transport)?;
        Ok(Some(Self {
            client,
            auth: Arc::new(auth),
        }))
    }

    pub async fn calendars(&self) -> Result<Vec<Calendar>, Error> {
        let mut url = endpoint(&["users", "me", "calendarList"]);
        url.query_pairs_mut()
            .append_pair("maxResults", "250")
            .append_pair("showHidden", "true")
            .append_pair("fields", "nextPageToken,items(id,summary,colorId,backgroundColor,foregroundColor,timeZone,accessRole,primary)");
        self.pages(url).await
    }

    pub async fn calendar(&self, id: &str) -> Result<Calendar, Error> {
        self.get(endpoint(&["users", "me", "calendarList", id]))
            .await
    }

    pub async fn events(
        &self,
        id: &str,
        min: DateTime<Utc>,
        max: DateTime<Utc>,
    ) -> Result<Vec<GoogleEvent>, Error> {
        self.event_pages(events_url(id, min, max)).await
    }

    pub async fn instances(
        &self,
        id: &str,
        series: &str,
        min: DateTime<Utc>,
        max: DateTime<Utc>,
    ) -> Result<Vec<GoogleEvent>, Error> {
        let mut url = endpoint(&["calendars", id, "events", series, "instances"]);
        url.query_pairs_mut()
            .append_pair("timeMin", &min.to_rfc3339())
            .append_pair("timeMax", &max.to_rfc3339())
            .append_pair("maxResults", "2500");
        self.event_pages(url).await
    }

    async fn event_pages(&self, mut url: Url) -> Result<Vec<GoogleEvent>, Error> {
        url.query_pairs_mut()
            .append_pair("fields", &format!("nextPageToken,items({EVENT_FIELDS})"));
        self.pages(url).await
    }

    pub async fn event(&self, id: &str, event: &str) -> Result<GoogleEvent, Error> {
        let mut url = endpoint(&["calendars", id, "events", event]);
        url.query_pairs_mut().append_pair("fields", EVENT_FIELDS);
        self.get(url).await
    }

    pub async fn event_labels(
        &self,
        id: &str,
        min: DateTime<Utc>,
        max: DateTime<Utc>,
    ) -> Result<Vec<EventLabel>, Error> {
        let mut legacy = events_url(id, min, max);
        legacy
            .query_pairs_mut()
            .append_pair("fields", "nextPageToken,items(id,eventLabelId)");
        let mut versioned = legacy.clone();
        versioned
            .query_pairs_mut()
            .append_pair("eventLabelVersion", "1");
        match self.pages(versioned).await {
            Err(Error::Status(StatusCode::BAD_REQUEST)) => self.pages(legacy).await,
            result => result,
        }
    }

    pub async fn labels(&self, id: &str) -> Result<Option<Vec<Label>>, Error> {
        let mut url = endpoint(&["calendars", id]);
        url.query_pairs_mut()
            .append_pair("fields", "labelProperties(eventLabels(id,backgroundColor))");
        let response: CalendarLabels = self.get(url).await?;
        Ok(response.label_properties.map(|labels| labels.event_labels))
    }

    pub async fn colors(&self) -> Result<Palette, Error> {
        self.get(endpoint(&["colors"])).await
    }

    async fn pages<T: DeserializeOwned>(&self, base: Url) -> Result<Vec<T>, Error> {
        let mut rows = Vec::new();
        let mut seen = HashSet::new();
        let mut url = base.clone();
        loop {
            let page: Page<T> = self.get(url).await?;
            rows.extend(page.items.unwrap_or_default());
            let Some(next) = page.next_page_token.filter(|next| !next.is_empty()) else {
                return Ok(rows);
            };
            if !seen.insert(next.clone()) {
                return Err(Error::Pagination);
            }
            url = base.clone();
            url.query_pairs_mut().append_pair("pageToken", &next);
        }
    }

    async fn get<T: DeserializeOwned>(&self, url: Url) -> Result<T, Error> {
        let response = match self.auth.as_ref() {
            Auth::Manual(token) => self.send(url, token).await?,
            Auth::OAuth(refresh) => {
                let token = refresh.token(&self.client).await.map_err(Error::OAuth)?;
                let mut response = self.send(url.clone(), &token).await?;
                if response.status() == StatusCode::UNAUTHORIZED {
                    refresh.invalidate(&token).await;
                    let renewed = refresh.token(&self.client).await.map_err(Error::OAuth)?;
                    response = self.send(url, &renewed).await?;
                }
                response
            }
        };
        if !response.status().is_success() {
            return Err(Error::Status(response.status()));
        }
        response.json().await.map_err(|_| Error::Response)
    }

    async fn send(&self, url: Url, access_token: &str) -> Result<Response, Error> {
        self.client
            .get(url)
            .bearer_auth(access_token.trim())
            .send()
            .await
            .map_err(|_| Error::Transport)
    }
}

fn endpoint(parts: &[&str]) -> Url {
    let mut url = Url::parse(BASE).expect("fixed Google API base URL");
    url.path_segments_mut()
        .expect("hierarchical HTTPS URL")
        .pop_if_empty()
        .extend(parts.iter().copied());
    url
}

fn events_url(id: &str, min: DateTime<Utc>, max: DateTime<Utc>) -> Url {
    let mut url = endpoint(&["calendars", id, "events"]);
    url.query_pairs_mut()
        .append_pair("timeMin", &min.to_rfc3339())
        .append_pair("timeMax", &max.to_rfc3339())
        .append_pair("singleEvents", "true")
        .append_pair("orderBy", "startTime")
        .append_pair("showDeleted", "true")
        .append_pair("maxResults", "2500");
    url
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page<T> {
    items: Option<Vec<T>>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Calendar {
    pub id: String,
    pub summary: String,
    pub color_id: Option<String>,
    pub background_color: Option<String>,
    #[cfg(feature = "google-validation")]
    pub foreground_color: Option<String>,
    pub time_zone: Option<String>,
    pub access_role: Option<String>,
    #[cfg(feature = "google-validation")]
    #[serde(default)]
    pub primary: bool,
}

impl Calendar {
    pub fn readable(&self) -> bool {
        matches!(
            self.access_role.as_deref(),
            Some("reader" | "writer" | "writerWithoutPrivateAccess" | "owner")
        )
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleEvent {
    pub id: String,
    pub summary: Option<String>,
    #[cfg(feature = "google-validation")]
    #[serde(rename = "iCalUID")]
    pub ical_uid: Option<String>,
    pub start: Option<EventTime>,
    pub end: Option<EventTime>,
    #[cfg(feature = "google-validation")]
    pub original_start_time: Option<EventTime>,
    #[serde(default)]
    pub end_time_unspecified: bool,
    pub recurring_event_id: Option<String>,
    #[cfg(feature = "google-validation")]
    pub recurrence: Option<Vec<String>>,
    pub status: Option<String>,
    pub color_id: Option<String>,
    #[cfg(feature = "google-validation")]
    pub event_label_id: Option<String>,
}

impl GoogleEvent {
    pub fn cancelled(&self) -> bool {
        self.status.as_deref() == Some("cancelled")
    }

    pub fn title(&self) -> &str {
        self.summary.as_deref().unwrap_or("Busy")
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventTime {
    pub date: Option<String>,
    pub date_time: Option<String>,
    pub time_zone: Option<String>,
}

impl EventTime {
    pub fn stamp(&self, calendar_zone: Option<&str>) -> Option<Stamp> {
        if let Some(date) = &self.date {
            return date.parse().ok().map(Stamp::Date);
        }
        let time = self.date_time.as_deref()?;
        if let Ok(time) = chrono::DateTime::parse_from_rfc3339(time) {
            return Some(Stamp::Instant(time.to_utc()));
        }
        let zone = self
            .time_zone
            .as_deref()
            .or(calendar_zone)?
            .parse::<chrono_tz::Tz>()
            .ok()?;
        let time = chrono::NaiveDateTime::parse_from_str(time, "%Y-%m-%dT%H:%M:%S%.f").ok()?;
        Some(Stamp::Instant(
            time.and_local_timezone(zone).earliest()?.to_utc(),
        ))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventLabel {
    pub id: String,
    pub event_label_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CalendarLabels {
    label_properties: Option<LabelProperties>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LabelProperties {
    #[serde(default)]
    event_labels: Vec<Label>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Label {
    pub id: String,
    pub background_color: String,
}

#[derive(Deserialize)]
pub struct Palette {
    pub event: BTreeMap<String, PaletteColor>,
    pub calendar: BTreeMap<String, PaletteColor>,
    #[cfg(feature = "google-validation")]
    pub updated: Option<String>,
}

#[derive(Deserialize)]
pub struct PaletteColor {
    pub background: String,
    #[cfg(feature = "google-validation")]
    pub foreground: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_calendar_id_as_one_path_segment() {
        let url = endpoint(&["calendars", "example/id?#%40", "events"]);
        assert_eq!(
            url.path(),
            "/calendar/v3/calendars/example%2Fid%3F%23%2540/events"
        );
    }
}
