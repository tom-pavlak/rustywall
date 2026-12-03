use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use chrono::{DateTime, Days, Local, NaiveDate, Utc};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::watch;

use crate::{
    calendar::{CalendarData, EventColor, WINDOW_DAYS, week_start},
    countdown,
    google::{self, api::Google},
    ics, meals,
    refresh::StartupRetries,
    settings,
};

const REFRESH_SECONDS: u64 = 300;
const MAX_FEED_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum SourceId {
    Ics(String),
    Google(String),
}

#[derive(Clone)]
pub enum Snapshot {
    Loading,
    Unavailable(String),
    Loaded {
        data: Arc<CalendarData>,
        synced_at: DateTime<Utc>,
        problem: Option<String>,
    },
}

impl Snapshot {
    pub fn loaded(data: Arc<CalendarData>) -> Self {
        Self::Loaded {
            data,
            synced_at: Utc::now(),
            problem: None,
        }
    }

    fn update(&mut self, result: Result<CalendarData, String>) {
        match result {
            Ok(data) => *self = Self::loaded(Arc::new(data)),
            Err(reason) => match self {
                Self::Loaded { problem, .. } => *problem = Some(reason),
                _ => *self = Self::Unavailable(reason),
            },
        }
    }

    pub fn problem(&self) -> Option<&str> {
        match self {
            Self::Unavailable(reason) => Some(reason),
            Self::Loaded { problem, .. } => problem.as_deref(),
            Self::Loading => None,
        }
    }

    pub fn synced_at(&self) -> Option<DateTime<Utc>> {
        match self {
            Self::Loaded { synced_at, .. } => Some(*synced_at),
            _ => None,
        }
    }
}

pub struct Source {
    pub id: SourceId,
    pub label: Option<String>,
    pub fallback_name: Option<String>,
    pub custom_color: Option<settings::CalendarColor>,
    pub snapshot: Snapshot,
}

impl Source {
    pub fn data(&self) -> Option<&CalendarData> {
        match &self.snapshot {
            Snapshot::Loaded { data, .. } => Some(data),
            _ => None,
        }
    }

    pub fn name(&self) -> &str {
        if let Some(label) = &self.label {
            return label;
        }
        self.source_name()
    }

    pub fn source_name(&self) -> &str {
        if let Snapshot::Loaded { data, .. } = &self.snapshot
            && let Some(name) = data.name.as_deref().filter(|name| !name.trim().is_empty())
        {
            return name;
        }
        self.fallback_name
            .as_deref()
            .unwrap_or_else(|| self.id.kind())
    }

    pub fn calendar_color(&self) -> Option<EventColor> {
        if let Some(color) = &self.custom_color {
            return Some(EventColor {
                accent: color.as_str().to_owned(),
                detail: "Custom calendar color".into(),
            });
        }
        let Snapshot::Loaded { data, .. } = &self.snapshot else {
            return None;
        };
        data.default_color.clone()
    }

    pub fn status(&self) -> &'static str {
        match self.snapshot {
            Snapshot::Loading => "Syncing",
            Snapshot::Unavailable(_) => "Unavailable",
            Snapshot::Loaded {
                problem: Some(_), ..
            } => "Using cached events",
            Snapshot::Loaded { .. } => "Synced",
        }
    }
}

impl SourceId {
    pub fn for_ics(url: &Url) -> Self {
        Self::ics_key(url.as_str())
    }

    pub fn ics_key(resource: &str) -> Self {
        Self::Ics(format!("{:x}", Sha256::digest(resource)))
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Ics(_) => "ICS calendar",
            Self::Google(_) => "Google Calendar",
        }
    }
}

#[derive(Clone, Default)]
pub struct Calendars {
    connections: Vec<Connection>,
    wall_count: usize,
    google: Option<Google>,
    countdowns: watch::Sender<countdown::Selections>,
}

#[derive(Clone)]
struct Connection {
    id: SourceId,
    label: Option<String>,
    fallback_name: Option<String>,
    receiver: watch::Receiver<Snapshot>,
}

impl Calendars {
    #[cfg(test)]
    pub fn fixtures(sources: impl IntoIterator<Item = Source>) -> Self {
        let connections: Vec<_> = sources
            .into_iter()
            .map(|source| {
                let (_, receiver) = watch::channel(source.snapshot);
                Connection {
                    id: source.id,
                    label: source.label,
                    fallback_name: source.fallback_name,
                    receiver,
                }
            })
            .collect();
        Self {
            wall_count: connections.len(),
            connections,
            google: None,
            countdowns: watch::Sender::default(),
        }
    }

    pub fn google(&self) -> Option<Google> {
        self.google.clone()
    }

    pub fn snapshots(&self, config: &settings::Config) -> Vec<Source> {
        self.snapshot_range(config, &self.connections[..self.wall_count])
    }

    pub fn meal_sources(&self, config: &settings::Config) -> Vec<Source> {
        self.snapshot_range(config, &self.connections[self.wall_count..])
    }

    fn snapshot_range(&self, config: &settings::Config, connections: &[Connection]) -> Vec<Source> {
        connections
            .iter()
            .enumerate()
            .map(|(index, connection)| {
                let preference = config.calendar_preference(&connection.id);
                let fallback_name =
                    connection
                        .fallback_name
                        .clone()
                        .unwrap_or_else(|| match &connection.id {
                            SourceId::Ics(_) => format!("ICS feed {}", index + 1),
                            SourceId::Google(id) => id.clone(),
                        });
                Source {
                    id: connection.id.clone(),
                    label: preference.map_or_else(
                        || connection.label.clone(),
                        |preference| preference.name.clone(),
                    ),
                    fallback_name: Some(fallback_name),
                    custom_color: preference.and_then(|preference| preference.color.clone()),
                    snapshot: connection.receiver.borrow().clone(),
                }
            })
            .collect()
    }

    pub fn configure(
        &mut self,
        config: &settings::Config,
        replace_google: bool,
        meals_directory: &Path,
    ) {
        let mut previous = std::mem::take(self);
        // Keep existing Google refresh tasks subscribed across source changes.
        std::mem::swap(&mut self.countdowns, &mut previous.countdowns);
        self.update_countdowns(&config.countdowns);
        self.google = if !replace_google && previous.google.is_some() {
            previous.google.take()
        } else {
            Google::configured(&config.google).unwrap_or_else(|error| {
                eprintln!("RustyWall: could not initialize Google Calendar ({error}).");
                None
            })
        };
        let ics_client = std::cell::OnceCell::new();
        for feed in &config.ics {
            let Some(url) = subscription_url(&feed.url) else {
                continue;
            };
            let id = SourceId::for_ics(&url);
            let existing = previous.take_source(&id);
            self.connect(id, existing, feed.label.clone(), None, false, || {
                ics_client
                    .get_or_init(ics_client_builder)
                    .clone()
                    .map(|client| Provider::Ics(client, url))
            });
        }
        for calendar_id in &config.google.ids {
            let id = SourceId::Google(calendar_id.clone());
            let existing = previous.take_source(&id);
            let google = self.google();
            let countdowns = self.countdowns.subscribe();
            self.connect(id, existing, None, None, replace_google, || {
                google.map(|client| Provider::Google(client, calendar_id.clone(), countdowns))
            });
        }
        self.wall_count = self.connections.len();
        for (index, feed) in config.meals.sources.iter().enumerate() {
            let id = feed.id();
            let existing = previous.take_source(&id);
            let fallback = match feed {
                meals::Source::Local(file) => file.display().to_string(),
                meals::Source::Subscription(_) => format!("Meal feed {}", index + 1),
            };
            self.connect(id, existing, None, Some(fallback), false, || match feed {
                meals::Source::Local(file) => Some(Provider::LocalIcs {
                    directory: meals_directory.to_path_buf(),
                    file: file.clone(),
                }),
                meals::Source::Subscription(link) => subscription_url(link).and_then(|url| {
                    ics_client
                        .get_or_init(ics_client_builder)
                        .clone()
                        .map(|client| Provider::Ics(client, url))
                }),
            });
        }
    }

    pub(super) fn update_countdowns(&self, selections: &countdown::Selections) {
        self.countdowns.send_replace(selections.clone());
    }

    fn take_source(&mut self, id: &SourceId) -> Option<watch::Receiver<Snapshot>> {
        let index = self
            .connections
            .iter()
            .position(|connection| &connection.id == id)?;
        Some(self.connections.swap_remove(index).receiver)
    }

    fn connect(
        &mut self,
        id: SourceId,
        previous: Option<watch::Receiver<Snapshot>>,
        label: Option<String>,
        fallback_name: Option<String>,
        replace: bool,
        provider: impl FnOnce() -> Option<Provider>,
    ) {
        if self
            .connections
            .iter()
            .any(|connection| connection.id == id)
        {
            return;
        }
        if let Some(previous) = previous.as_ref().filter(|_| !replace) {
            self.connections.push(Connection {
                id,
                label,
                fallback_name,
                receiver: previous.clone(),
            });
            return;
        }
        let provider = provider();
        let snapshot = match &provider {
            None => Snapshot::Unavailable(match &id {
                SourceId::Ics(_) => "Could not initialize the ICS client.".into(),
                SourceId::Google(_) => "Connect your Google account in Settings.".into(),
            }),
            Some(_) => Snapshot::Loading,
        };
        let receiver = watch_source(snapshot, id.kind(), provider);
        self.connections.push(Connection {
            id,
            label,
            fallback_name,
            receiver,
        });
    }
}

enum Provider {
    Ics(Client, Url),
    LocalIcs { directory: PathBuf, file: PathBuf },
    Google(Google, String, watch::Receiver<countdown::Selections>),
}

fn ics_client_builder() -> Option<Client> {
    Client::builder()
        .https_only(true)
        .referer(false)
        .timeout(Duration::from_secs(20))
        .build()
        .ok()
}

fn watch_source(
    initial: Snapshot,
    label: &'static str,
    provider: Option<Provider>,
) -> watch::Receiver<Snapshot> {
    let (sender, receiver) = watch::channel(initial);
    if let Some(provider) = provider {
        tokio::spawn(refresh(sender, label, provider));
    }
    receiver
}

pub fn subscription_url(value: &str) -> Option<Url> {
    let value = value.trim();
    let mut url = if let Some(rest) = value.strip_prefix("webcal://") {
        Url::parse(&format!("https://{rest}"))
    } else {
        Url::parse(value)
    }
    .ok()?;
    url.set_fragment(None);
    (url.scheme() == "https" && url.host_str().is_some()).then_some(url)
}

async fn refresh(sender: watch::Sender<Snapshot>, label: &'static str, provider: Provider) {
    let mut startup = StartupRetries::new();
    while !sender.is_closed() {
        let current_week = week_start(Local::now().date_naive());
        let from = current_week - Days::new(crate::remote::NAVIGATION_DAYS);
        let until = current_week + Days::new(WINDOW_DAYS + crate::remote::NAVIGATION_DAYS + 7);
        let update = match &provider {
            Provider::Ics(client, url) => load_ics(client, url.clone(), from, until, current_week)
                .await
                .map_err(str::to_owned),
            Provider::LocalIcs { directory, file } => {
                let directory = directory.clone();
                let file = file.clone();
                tokio::task::spawn_blocking(move || {
                    let bytes = read_meals_file(directory, file)?;
                    ics::parse(&bytes, from, until)
                })
                .await
                .unwrap_or(Err("calendar processing failed"))
                .map_err(str::to_owned)
            }
            Provider::Google(client, calendar_id, countdowns) => {
                let id = SourceId::Google(calendar_id.clone());
                let selections: Vec<_> = countdowns
                    .borrow()
                    .keys()
                    .filter(|selection| selection.source == id)
                    .cloned()
                    .collect();
                google::load(client, calendar_id, from, until, &selections)
                    .await
                    .map_err(|error| error.to_string())
            }
        };
        match &update {
            Ok(data) => {
                if let Some(issues) = data.issue_summary() {
                    eprintln!("RustyWall {label} import issues — {issues}");
                }
            }
            Err(reason) => eprintln!("RustyWall: {label} refresh failed ({reason})."),
        }
        let delay = startup.next_delay(
            update.is_err() && !matches!(&provider, Provider::LocalIcs { .. }),
            Duration::from_secs(REFRESH_SECONDS),
        );
        sender.send_modify(|snapshot| snapshot.update(update));
        tokio::select! {
            _ = sender.closed() => break,
            _ = tokio::time::sleep(delay) => {},
        }
    }
}

fn read_meals_file(directory: PathBuf, file: PathBuf) -> Result<Vec<u8>, &'static str> {
    if !meals::valid_filename(&file) {
        return Err("Use a relative .ics filename inside the meals directory.");
    }
    let directory =
        fs::canonicalize(directory).map_err(|_| "Could not open the meals directory.")?;
    let file =
        fs::canonicalize(directory.join(file)).map_err(|_| "Could not find the meals file.")?;
    if !file.starts_with(&directory) || !file.is_file() {
        return Err("Use a regular .ics file inside the meals directory.");
    }
    let mut bytes = Vec::new();
    File::open(file)
        .and_then(|file| file.take(MAX_FEED_BYTES as u64 + 1).read_to_end(&mut bytes))
        .map_err(|_| "Could not read the meals file.")?;
    if bytes.len() > MAX_FEED_BYTES {
        return Err("the feed exceeded 16 MiB");
    }
    Ok(bytes)
}

async fn load_ics(
    client: &Client,
    url: Url,
    from: NaiveDate,
    until: NaiveDate,
    current_week: NaiveDate,
) -> Result<CalendarData, &'static str> {
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|_| "download failed")?;
    if !response.status().is_success() {
        return Err("the feed returned an HTTP error");
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_FEED_BYTES as u64)
    {
        return Err("the feed exceeded 16 MiB");
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "download interrupted")? {
        if chunk.len() > MAX_FEED_BYTES - bytes.len() {
            return Err("the feed exceeded 16 MiB");
        }
        bytes.extend_from_slice(&chunk);
    }

    tokio::task::spawn_blocking(move || ics::parse_for_display(&bytes, from, until, current_week))
        .await
        .map_err(|_| "calendar processing failed")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn replacing_credentials_discards_events_before_refresh() {
        let config = settings::Config {
            google: settings::Google {
                ids: vec!["shared-calendar".into()],
                token: Some("test-token".into()),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut calendars = Calendars::fixtures([Source {
            id: SourceId::Google("shared-calendar".into()),
            label: None,
            fallback_name: None,
            custom_color: None,
            snapshot: Snapshot::loaded(Arc::new(CalendarData::default())),
        }]);
        calendars.configure(&config, true, Path::new("."));
        let mut snapshot = calendars.connections[0].receiver.borrow().clone();
        assert!(matches!(snapshot, Snapshot::Loading));
        snapshot.update(Err("permission denied".into()));
        assert!(matches!(snapshot, Snapshot::Unavailable(_)));
    }

    #[tokio::test(start_paused = true)]
    async fn local_meals_refresh_edits_and_keep_the_last_success_during_failures() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("lunch.ics");
        let date = meals::school_days(week_start(Local::now().date_naive()))[0];
        let write = |title, status| {
            fs::write(
                &path,
                format!(
                    "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:menu\r\n\
                     DTSTART;VALUE=DATE:{}\r\nSUMMARY:{title}\r\nSTATUS:{status}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
                    date.format("%Y%m%d"),
                ),
            )
            .unwrap();
        };
        write("Original text", "CONFIRMED");
        let source = meals::Source::parse("lunch.ics").unwrap();
        let config = settings::Config {
            meals: meals::Config {
                sources: vec![source],
                ..meals::Config::default()
            },
            ..settings::Config::default()
        };
        let mut calendars = Calendars::default();
        calendars.configure(&config, false, directory.path());
        let mut updates = calendars.connections[0].receiver.clone();
        let menu = |snapshot: &Snapshot| {
            let Snapshot::Loaded { data, .. } = snapshot else {
                panic!("expected a successful snapshot");
            };
            data.events.get(&date).map(|events| events[0].title.clone())
        };
        updates.changed().await.unwrap();
        let first = updates.borrow_and_update().clone();
        assert_eq!(menu(&first).as_deref(), Some("Original text"));

        write("Edited text", "CONFIRMED");
        tokio::time::advance(Duration::from_secs(REFRESH_SECONDS - 1)).await;
        assert!(!updates.has_changed().unwrap());
        tokio::time::advance(Duration::from_secs(1)).await;
        updates.changed().await.unwrap();
        let edited = updates.borrow_and_update().clone();
        assert_eq!(menu(&edited).as_deref(), Some("Edited text"));

        fs::remove_file(&path).unwrap();
        tokio::time::advance(Duration::from_secs(REFRESH_SECONDS)).await;
        updates.changed().await.unwrap();
        let stale = updates.borrow_and_update().clone();
        assert_eq!(menu(&stale).as_deref(), Some("Edited text"));
        assert_eq!(stale.synced_at(), edited.synced_at());
        assert!(stale.problem().is_some());

        write("Edited text", "CANCELLED");
        tokio::time::advance(Duration::from_secs(REFRESH_SECONDS)).await;
        updates.changed().await.unwrap();
        let recovered = updates.borrow_and_update().clone();
        assert!(menu(&recovered).is_none());
        assert!(recovered.problem().is_none());
    }

    #[tokio::test]
    async fn configured_calendars_and_schools_share_one_connection_per_source() {
        let directory = tempfile::tempdir().unwrap();
        let subscription = meals::Source::parse("webcal://example.test/menu.ics").unwrap();
        let local = meals::Source::parse("breakfast.ics").unwrap();
        let id = subscription.id();
        let mut config = settings::Config {
            ics: vec![settings::IcsSubscription {
                url: "https://example.test/menu.ics".into(),
                label: None,
            }],
            meals: meals::Config {
                sources: vec![subscription.clone(), local.clone(), local.clone()],
                schools: ["first", "second"]
                    .map(|name| meals::School {
                        id: name.into(),
                        name: name.into(),
                        enabled: true,
                        breakfast: Some(local.id()),
                        lunch: Some(id.clone()),
                    })
                    .into(),
            },
            ..settings::Config::default()
        };
        let mut calendars = Calendars::default();
        calendars.configure(&config, false, directory.path());
        assert_eq!(calendars.connections.len(), 2);
        assert_eq!(calendars.snapshots(&config)[0].id, id);
        assert_eq!(calendars.meal_sources(&config)[0].id, local.id());
        let shared = calendars.connections[0].receiver.clone();

        config.ics.clear();
        config.meals.schools.reverse();
        calendars.configure(&config, false, directory.path());
        assert!(calendars.snapshots(&config).is_empty());
        assert_eq!(calendars.meal_sources(&config).len(), 2);
        assert!(calendars.connections[0].receiver.same_channel(&shared));

        let (local_sender, local_receiver) = watch::channel(Snapshot::Loading);
        calendars.connections[1].receiver = local_receiver;
        config
            .meals
            .sources
            .retain(|source| source.id() != local.id());
        calendars.configure(&config, false, directory.path());
        assert!(local_sender.is_closed());
        assert_eq!(calendars.meal_sources(&config).len(), 1);
        assert!(calendars.connections[0].receiver.same_channel(&shared));
    }

    #[cfg(unix)]
    #[test]
    fn local_meals_reject_paths_and_symlinks_that_escape_the_directory() {
        use std::os::unix::fs::symlink;

        for filename in [
            "../outside.ics",
            "/outside.ics",
            "sub/../outside.ics",
            "http://host/file.ics",
        ] {
            assert!(meals::Source::parse(filename).is_err());
        }
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("meals");
        fs::create_dir(&directory).unwrap();
        let outside = root.path().join("outside.ics");
        fs::write(&outside, "outside").unwrap();
        symlink(outside, directory.join("link.ics")).unwrap();
        assert!(read_meals_file(directory, "link.ics".into()).is_err());
    }

    #[test]
    fn subscription_links_use_https() {
        let url = subscription_url(" webcal://calendar.example/secret/feed.ics ").unwrap();
        assert_eq!(url.as_str(), "https://calendar.example/secret/feed.ics");
        assert!(subscription_url("http://calendar.example/secret/feed.ics").is_none());
        assert!(subscription_url("file:///secret/feed.ics").is_none());
    }

    #[test]
    fn failed_refresh_keeps_the_last_successful_data_until_replaced() {
        let mut snapshot = Snapshot::Loading;
        snapshot.update(Err("first request failed".into()));
        assert_eq!(snapshot.problem(), Some("first request failed"));
        assert!(snapshot.synced_at().is_none());

        snapshot.update(Ok(CalendarData::default()));
        let synced_at = snapshot.synced_at().unwrap();
        let Snapshot::Loaded { data: original, .. } = snapshot.clone() else {
            panic!()
        };
        snapshot.update(Err("temporary outage".into()));
        let Snapshot::Loaded { data: stale, .. } = snapshot.clone() else {
            panic!()
        };
        assert!(Arc::ptr_eq(&original, &stale));
        assert_eq!(snapshot.problem(), Some("temporary outage"));
        assert_eq!(snapshot.synced_at(), Some(synced_at));
        snapshot.update(Ok(CalendarData::default()));
        let Snapshot::Loaded {
            data: fresh,
            problem: None,
            ..
        } = snapshot
        else {
            panic!()
        };
        assert!(!Arc::ptr_eq(&fresh, &stale));
    }
}
