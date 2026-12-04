use std::{io, path::PathBuf, sync::Arc};

use reqwest::header::HeaderValue;
use serde::{Deserialize, Serialize};

use crate::{
    appearance,
    calendar::{DAYS_PER_WEEK, WINDOW_DAYS, hex_color},
    config_file, countdown, display_names,
    feed::{SourceId, subscription_url},
    google::oauth,
    location::{Location, PostalCode, PostalLocation},
    meals, weather,
};

#[derive(Clone, Default)]
pub struct Config {
    pub ics: Vec<IcsSubscription>,
    pub meals: meals::Config,
    pub display_names: display_names::Mappings,
    pub countdowns: countdown::Selections,
    pub google: Google,
    pub calendar_preferences: Vec<CalendarPreference>,
    pub display_mode: appearance::DisplayMode,
    pub wrap_event_titles: bool,
    pub background: appearance::Background,
    pub season: appearance::Season,
    pub lighting: appearance::Lighting,
    pub typography: appearance::Typography,
    pub calendar_accent: Option<CalendarColor>,
    pub show_calendar_legend: bool,
    pub show_wall_version: bool,
    pub legend_mode: LegendMode,
    pub legend_entries: Vec<LegendEntry>,
    pub sidebar: Sidebar,
    pub weather: Weather,
}

// Even on the last day of the current week, the grid has this many future days.
pub const SIDEBAR_MAX_LOOKAHEAD: u8 = (WINDOW_DAYS as usize - DAYS_PER_WEEK) as u8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SidebarOrder {
    #[default]
    TodayFirst,
    UpcomingFirst,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct SidebarModules {
    pub today: bool,
    pub upcoming: bool,
    pub chores: bool,
    pub rewards: bool,
}

impl SidebarModules {
    pub fn has_calendar_modules(self) -> bool {
        self.today || self.upcoming
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Sidebar {
    pub calendar: SidebarModules,
    pub agenda: SidebarModules,
    pub order: SidebarOrder,
    pub lookahead: u8,
    pub show_elapsed: bool,
}

impl Default for Sidebar {
    fn default() -> Self {
        Self {
            calendar: SidebarModules::default(),
            agenda: SidebarModules::default(),
            order: SidebarOrder::TodayFirst,
            lookahead: 7,
            show_elapsed: true,
        }
    }
}

impl Sidebar {
    pub fn modules(self, mode: appearance::DisplayMode) -> SidebarModules {
        match mode {
            appearance::DisplayMode::Calendar => self.calendar,
            appearance::DisplayMode::Agenda => self.agenda,
        }
    }

    fn bounded(mut self) -> Self {
        self.lookahead = self.lookahead.clamp(1, SIDEBAR_MAX_LOOKAHEAD);
        self
    }

    fn with_legacy_chores(mut self, enabled: bool) -> Self {
        if enabled {
            self.calendar.chores = true;
            self.agenda.chores = true;
        }
        self
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(untagged)]
enum StoredSidebar {
    PerView(Sidebar),
    Legacy(LegacySidebar),
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct LegacySidebar {
    today: bool,
    upcoming: bool,
    #[serde(rename = "width", skip_serializing)]
    _width: Option<u8>,
    order: SidebarOrder,
    lookahead: u8,
    show_elapsed: bool,
}

impl Default for LegacySidebar {
    fn default() -> Self {
        let sidebar = Sidebar::default();
        Self {
            today: false,
            upcoming: false,
            _width: None,
            order: sidebar.order,
            lookahead: sidebar.lookahead,
            show_elapsed: sidebar.show_elapsed,
        }
    }
}

impl LegacySidebar {
    fn migrate(self, chores: bool) -> Sidebar {
        Sidebar {
            calendar: SidebarModules {
                today: self.today,
                upcoming: self.upcoming,
                chores,
                rewards: false,
            },
            agenda: SidebarModules {
                chores,
                ..SidebarModules::default()
            },
            order: self.order,
            lookahead: self.lookahead,
            show_elapsed: self.show_elapsed,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct CalendarPreference {
    pub source: SourceId,
    pub name: Option<String>,
    pub color: Option<CalendarColor>,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "String")]
pub struct CalendarColor(String);

impl CalendarColor {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for CalendarColor {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        hex_color(&value)
            .map(Self)
            .ok_or("Choose a valid calendar color.")
    }
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct LegendEntry {
    pub label: String,
    pub color: CalendarColor,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LegendMode {
    #[default]
    Calendar,
    Custom,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct IcsSubscription {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl IcsSubscription {
    fn source_id(&self) -> Option<SourceId> {
        subscription_url(&self.url).map(|url| SourceId::for_ics(&url))
    }
}

#[derive(Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct Google {
    pub ids: Vec<String>,
    pub token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<oauth::Connection>,
}

impl Google {
    pub fn auth_changed(&self, previous: &Self) -> bool {
        self.token != previous.token || self.oauth != previous.oauth
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WeatherMode {
    #[default]
    Off,
    Forecast,
    Fixture,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WeatherProvider {
    #[default]
    Nws,
    OpenMeteo,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TemperatureUnit {
    #[default]
    Fahrenheit,
    Celsius,
}

impl TemperatureUnit {
    pub fn value(self, fahrenheit: i16) -> i16 {
        match self {
            Self::Fahrenheit => fahrenheit,
            Self::Celsius => ((f64::from(fahrenheit) - 32.0) * 5.0 / 9.0).round() as i16,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Fahrenheit => "Fahrenheit",
            Self::Celsius => "Celsius",
        }
    }
}

#[derive(Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct Weather {
    pub mode: WeatherMode,
    #[serde(default)]
    pub provider: WeatherProvider,
    #[serde(default)]
    pub temperature_unit: TemperatureUnit,
    pub location: Option<Location>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub postal_location: Option<PostalLocation>,
    pub user_agent: Option<String>,
}

impl Config {
    fn from_env() -> Self {
        let ics = env_field("RUSTYWALL_ICS_URL").and_then(|raw| match subscription_url(&raw) {
            Some(url) => Some(url.to_string()),
            None => {
                eprintln!("RustyWall: RUSTYWALL_ICS_URL must be an HTTPS or webcal URL.");
                None
            }
        });

        let mut ids = google_ids(&env_field("RUSTYWALL_GOOGLE_CALENDAR_IDS").unwrap_or_default());
        ids.retain(|id| {
            if id == "primary" {
                eprintln!("RustyWall: RUSTYWALL_GOOGLE_CALENDAR_IDS expects actual calendar IDs.");
                return false;
            }
            true
        });
        let token = env_field("GOOGLE_ACCESS_TOKEN");

        let background = match env_field("RUSTYWALL_BACKGROUND").as_deref() {
            Some("none") => appearance::Background::None,
            None | Some("seasonal") => appearance::Background::Seasonal,
            Some(_) => {
                eprintln!("RustyWall: RUSTYWALL_BACKGROUND expects seasonal or none.");
                appearance::Background::Seasonal
            }
        };
        let (mode, location) = match env_field("RUSTYWALL_WEATHER").as_deref() {
            None => (WeatherMode::Off, None),
            Some("fixture") => (WeatherMode::Fixture, None),
            Some(raw) => match raw.parse() {
                Ok(location) => (WeatherMode::Forecast, Some(location)),
                Err(()) => {
                    eprintln!(
                        "RustyWall: RUSTYWALL_WEATHER expects latitude,longitude or fixture."
                    );
                    (WeatherMode::Off, None)
                }
            },
        };
        Self {
            ics: ics
                .into_iter()
                .map(|url| IcsSubscription { url, label: None })
                .collect(),
            google: Google {
                ids,
                token,
                oauth: None,
            },
            meals: meals::Config::default(),
            display_names: display_names::Mappings::default(),
            countdowns: countdown::Selections::default(),
            calendar_preferences: Vec::new(),
            display_mode: appearance::DisplayMode::default(),
            wrap_event_titles: false,
            background,
            season: appearance::Season::Automatic,
            lighting: appearance::Lighting::Automatic,
            typography: appearance::Typography::default(),
            calendar_accent: None,
            show_calendar_legend: false,
            show_wall_version: false,
            legend_mode: LegendMode::default(),
            legend_entries: Vec::new(),
            sidebar: Sidebar::default(),
            weather: Weather {
                mode,
                location,
                user_agent: env_field("RUSTYWALL_NWS_USER_AGENT"),
                ..Weather::default()
            },
        }
    }

    pub fn appearance(&self) -> appearance::Settings {
        appearance::Settings {
            display_mode: self.display_mode,
            background: self.background,
            season: self.season,
            lighting: self.lighting,
            typography: self.typography,
            calendar_accent: self
                .calendar_accent
                .as_ref()
                .map(|color| color.as_str().to_owned()),
            show_calendar_legend: self.show_calendar_legend,
            show_wall_version: self.show_wall_version,
            location: self
                .weather
                .location
                .filter(|_| self.weather.mode == WeatherMode::Forecast),
        }
    }

    pub fn calendar_preference(&self, source: &SourceId) -> Option<&CalendarPreference> {
        self.calendar_preferences
            .iter()
            .find(|preference| &preference.source == source)
    }

    pub fn validate_meal_sources(&self, school: &meals::School) -> Result<(), &'static str> {
        let saved = self
            .meals
            .schools
            .iter()
            .find(|saved| saved.id == school.id);
        for id in [&school.breakfast, &school.lunch].into_iter().flatten() {
            let available = self.meals.sources.iter().any(|feed| feed.id() == *id)
                || match id {
                    SourceId::Google(id) => self.google.ids.contains(id),
                    SourceId::Ics(_) => self
                        .ics
                        .iter()
                        .any(|feed| feed.source_id().as_ref() == Some(id)),
                };
            if !available && !saved.is_some_and(|saved| saved.uses_source(id)) {
                return Err("A selected feed was removed. Choose a different source.");
            }
        }
        Ok(())
    }
}

fn env_field(name: &str) -> Option<String> {
    match std::env::var_os(name)?.into_string() {
        Ok(value) if !value.trim().is_empty() => Some(value.trim().to_owned()),
        Err(_) => {
            eprintln!("RustyWall: {name} is not valid text.");
            None
        }
        _ => None,
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Secret {
    Value(String),
    Cleared,
}

impl Secret {
    fn value(&self) -> Option<String> {
        match self {
            Self::Value(value) => Some(value.clone()),
            Self::Cleared => None,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
struct GoogleOverrides {
    ids: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    token: Option<Secret>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    oauth: Option<oauth::Connection>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(untagged)]
enum IcsOverrides {
    Subscriptions(Vec<IcsSubscription>),
    Single(Secret),
}

#[derive(Clone, Deserialize, Serialize)]
struct SavedCountdown {
    #[serde(flatten)]
    selection: countdown::Selection,
    #[serde(flatten)]
    presentation: countdown::Presentation,
}

#[derive(Clone, Default, Deserialize, Serialize)]
struct Overrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    ics: Option<IcsOverrides>,
    #[serde(skip_serializing_if = "Option::is_none")]
    meals: Option<meals::Config>,
    #[serde(default, skip_serializing_if = "display_names::Mappings::is_empty")]
    display_names: display_names::Mappings,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    countdowns: Vec<SavedCountdown>,
    #[serde(skip_serializing_if = "Option::is_none")]
    google: Option<GoogleOverrides>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    calendar_preferences: Vec<CalendarPreference>,
    #[serde(skip_serializing_if = "Option::is_none")]
    display_mode: Option<appearance::DisplayMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    wrap_event_titles: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    background: Option<appearance::Background>,
    #[serde(skip_serializing_if = "Option::is_none")]
    season: Option<appearance::Season>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lighting: Option<appearance::Lighting>,
    #[serde(skip_serializing_if = "Option::is_none")]
    typography: Option<appearance::Typography>,
    #[serde(skip_serializing_if = "Option::is_none")]
    calendar_accent: Option<CalendarColor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    show_calendar_legend: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    show_wall_version: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    legend_mode: Option<LegendMode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    legend_entries: Vec<LegendEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sidebar: Option<StoredSidebar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    weather: Option<Weather>,
}

#[derive(Clone)]
pub struct Store {
    pub chores: Arc<crate::chores::Store>,
    path: PathBuf,
    defaults: Config,
    saved: Overrides,
}

impl Store {
    pub fn from_env() -> io::Result<Self> {
        let path = config_file::data_path("RUSTYWALL_SETTINGS_FILE", "rustywall-settings.json");
        Self::open(path, Config::from_env())
    }

    pub fn open(path: PathBuf, defaults: Config) -> io::Result<Self> {
        let saved = config_file::read(&path)?;
        let chores = crate::chores::Store::open(path.with_file_name("rustywall-chores.json"))?;
        Ok(Self {
            chores: Arc::new(chores),
            path,
            defaults,
            saved,
        })
    }

    pub fn config(&self) -> Config {
        Config {
            ics: self.ics_subscriptions(),
            meals: self.meal_sources().clone(),
            display_names: self.saved.display_names.clone(),
            countdowns: self
                .saved
                .countdowns
                .iter()
                .map(|entry| (entry.selection.clone(), entry.presentation.clone()))
                .collect(),
            google: self.saved.google.as_ref().map_or_else(
                || self.defaults.google.clone(),
                |saved| Google {
                    ids: saved.ids.clone(),
                    oauth: saved.oauth.clone(),
                    token: saved
                        .token
                        .as_ref()
                        .map_or_else(|| self.defaults.google.token.clone(), Secret::value),
                },
            ),
            calendar_preferences: self.saved.calendar_preferences.clone(),
            display_mode: self
                .saved
                .display_mode
                .unwrap_or(self.defaults.display_mode),
            wrap_event_titles: self
                .saved
                .wrap_event_titles
                .unwrap_or(self.defaults.wrap_event_titles),
            background: self.saved.background.unwrap_or(self.defaults.background),
            season: self.saved.season.unwrap_or(self.defaults.season),
            lighting: self.saved.lighting.unwrap_or(self.defaults.lighting),
            typography: self.saved.typography.unwrap_or(self.defaults.typography),
            calendar_accent: self.saved.calendar_accent.clone(),
            show_calendar_legend: self
                .saved
                .show_calendar_legend
                .unwrap_or(self.defaults.show_calendar_legend),
            show_wall_version: self
                .saved
                .show_wall_version
                .unwrap_or(self.defaults.show_wall_version),
            legend_entries: self.saved.legend_entries.clone(),
            legend_mode: self.saved.legend_mode.unwrap_or(self.defaults.legend_mode),
            sidebar: self.sidebar(),
            weather: self
                .saved
                .weather
                .clone()
                .unwrap_or_else(|| self.defaults.weather.clone()),
        }
    }

    fn sidebar(&self) -> Sidebar {
        match self.saved.sidebar {
            Some(StoredSidebar::PerView(sidebar)) => sidebar,
            Some(StoredSidebar::Legacy(sidebar)) => {
                sidebar.migrate(self.chores.data.legacy_sidebar)
            }
            None => self
                .defaults
                .sidebar
                .with_legacy_chores(self.chores.data.legacy_sidebar),
        }
        .bounded()
    }

    fn ics_subscriptions(&self) -> Vec<IcsSubscription> {
        match &self.saved.ics {
            None => self.defaults.ics.clone(),
            Some(IcsOverrides::Subscriptions(subscriptions)) => subscriptions.clone(),
            Some(IcsOverrides::Single(secret)) => secret
                .value()
                .into_iter()
                .map(|url| IcsSubscription { url, label: None })
                .collect(),
        }
    }

    fn meal_sources(&self) -> &meals::Config {
        self.saved.meals.as_ref().unwrap_or(&self.defaults.meals)
    }

    fn google_ids(&self) -> Vec<String> {
        self.saved.google.as_ref().map_or_else(
            || self.defaults.google.ids.clone(),
            |google| google.ids.clone(),
        )
    }

    pub fn save(&mut self, change: Change) -> io::Result<()> {
        let mut updated = self.saved.clone();
        if matches!(updated.sidebar, Some(StoredSidebar::Legacy(_)))
            || (updated.sidebar.is_none() && self.chores.data.legacy_sidebar)
        {
            updated.sidebar = Some(StoredSidebar::PerView(self.sidebar()));
        }
        match change {
            Change::AddIcs(subscription) => {
                let mut subscriptions = self.ics_subscriptions();
                let id = subscription.source_id();
                if subscriptions
                    .iter()
                    .any(|existing| existing.source_id() == id)
                {
                    return Ok(());
                }
                subscriptions.push(subscription);
                updated.ics = Some(IcsOverrides::Subscriptions(subscriptions));
            }
            Change::Meals(edit) => {
                let mut meals = self.meal_sources().clone();
                meals.apply(edit, |id| {
                    self.ics_subscriptions()
                        .iter()
                        .any(|feed| feed.source_id().as_ref() == Some(id))
                });
                updated.meals = Some(meals);
            }
            Change::DisplayNames(change) => updated.display_names.apply(change),
            Change::Countdowns(selections) => {
                updated.countdowns = selections
                    .into_iter()
                    .map(|(selection, presentation)| SavedCountdown {
                        selection,
                        presentation,
                    })
                    .collect();
            }
            Change::RemoveCalendar(id) => {
                match &id {
                    SourceId::Ics(_) => {
                        let mut subscriptions = self.ics_subscriptions();
                        let original_len = subscriptions.len();
                        subscriptions
                            .retain(|subscription| subscription.source_id().as_ref() != Some(&id));
                        if subscriptions.len() == original_len {
                            return Ok(());
                        }
                        updated.ics = Some(IcsOverrides::Subscriptions(subscriptions));
                    }
                    SourceId::Google(calendar_id) => {
                        let mut ids = self.google_ids();
                        let original_len = ids.len();
                        ids.retain(|id| id != calendar_id);
                        if ids.len() == original_len {
                            return Ok(());
                        }
                        let (token, oauth) = updated
                            .google
                            .map_or((None, None), |google| (google.token, google.oauth));
                        updated.google = Some(GoogleOverrides { ids, token, oauth });
                    }
                }
                updated
                    .calendar_preferences
                    .retain(|preference| preference.source != id);
            }
            Change::UpdateCalendar(preference) => {
                let configured = match &preference.source {
                    SourceId::Ics(_) => self.ics_subscriptions().iter().any(|subscription| {
                        subscription.source_id().as_ref() == Some(&preference.source)
                    }),
                    SourceId::Google(id) => self.google_ids().contains(id),
                };
                if !configured {
                    return Ok(());
                }
                updated
                    .calendar_preferences
                    .retain(|previous| previous.source != preference.source);
                updated.calendar_preferences.push(preference);
            }
            Change::Google { mut ids, token } => {
                ids.extend(self.google_ids());
                ids.sort_unstable();
                ids.dedup();
                let (previous_token, previous_oauth) = updated
                    .google
                    .map_or((None, None), |google| (google.token, google.oauth));
                let oauth = if token.is_none() {
                    previous_oauth
                } else {
                    None
                };
                updated.google = Some(GoogleOverrides {
                    ids,
                    token: token.or(previous_token),
                    oauth,
                });
            }
            Change::ConnectGoogle(oauth) => {
                updated.google = Some(GoogleOverrides {
                    ids: self.google_ids(),
                    token: Some(Secret::Cleared),
                    oauth: Some(oauth),
                });
            }
            Change::DisconnectGoogle => {
                updated.google = Some(GoogleOverrides {
                    ids: self.google_ids(),
                    token: Some(Secret::Cleared),
                    oauth: None,
                });
            }
            Change::Display {
                background,
                season,
                lighting,
                calendar_accent,
                show_calendar_legend,
                show_wall_version,
                legend_mode,
                legend_entries,
            } => {
                updated.background = Some(background);
                updated.season = season.or(updated.season);
                updated.lighting = lighting.or(updated.lighting);
                if let Some(accent) = calendar_accent {
                    updated.calendar_accent = accent;
                }
                updated.show_calendar_legend = Some(show_calendar_legend);
                updated.show_wall_version = Some(show_wall_version);
                updated.legend_mode = legend_mode.or(updated.legend_mode);
                if let Some(entries) = legend_entries {
                    updated.legend_entries = entries;
                }
            }
            Change::Typography(typography) => updated.typography = Some(typography),
            Change::DisplayMode(mode) => updated.display_mode = Some(mode),
            Change::CalendarLayout {
                display_mode,
                wrap_event_titles,
            } => {
                updated.display_mode = display_mode.or(updated.display_mode);
                updated.wrap_event_titles = Some(wrap_event_titles);
            }
            Change::Sidebar(sidebar) => updated.sidebar = Some(StoredSidebar::PerView(sidebar)),
            Change::Weather(weather) => updated.weather = Some(weather),
        }
        let directory = config_file::save(&self.path, &updated)?;
        // The rename already committed, even if the durability check fails.
        self.saved = updated;
        directory.sync_all().map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("settings replaced but directory sync failed ({error})"),
            )
        })
    }
}

pub enum Change {
    AddIcs(IcsSubscription),
    Meals(meals::Edit),
    DisplayNames(display_names::Change),
    Countdowns(countdown::Selections),
    RemoveCalendar(SourceId),
    UpdateCalendar(CalendarPreference),
    Google {
        ids: Vec<String>,
        token: Option<Secret>,
    },
    ConnectGoogle(oauth::Connection),
    DisconnectGoogle,
    Display {
        background: appearance::Background,
        season: Option<appearance::Season>,
        lighting: Option<appearance::Lighting>,
        calendar_accent: Option<Option<CalendarColor>>,
        show_calendar_legend: bool,
        show_wall_version: bool,
        legend_mode: Option<LegendMode>,
        legend_entries: Option<Vec<LegendEntry>>,
    },
    Typography(appearance::Typography),
    DisplayMode(appearance::DisplayMode),
    CalendarLayout {
        display_mode: Option<appearance::DisplayMode>,
        wrap_event_titles: bool,
    },
    Sidebar(Sidebar),
    Weather(Weather),
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Section {
    Calendar,
    #[serde(rename = "calendar_layout")]
    CalendarLayout,
    Ics,
    Meals,
    Google,
    Display,
    Typography,
    DisplayNames,
    Sidebar,
    Weather,
    Countdowns,
    Household,
}

impl Section {
    pub fn saved_url(self) -> &'static str {
        match self {
            Self::Calendar => "/settings?saved=calendar#calendars",
            Self::CalendarLayout => "/settings?saved=calendar_layout#calendar-layout",
            Self::Ics => "/settings?saved=ics#calendars",
            Self::Meals => "/settings?saved=meals#school-meals",
            Self::Google => "/settings?saved=google#calendars",
            Self::Display => "/settings?saved=display#display",
            Self::Typography => "/settings?saved=typography#typography",
            Self::DisplayNames => "/settings?saved=displaynames#display-names",
            Self::Sidebar => "/settings?saved=sidebar#sidebar",
            Self::Weather => "/settings?saved=weather#weather",
            Self::Household => "/settings?saved=household#household",
            Self::Countdowns => "/settings?saved=countdowns#countdowns",
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MealAction {
    Add,
    Save,
    Remove,
    MoveUp,
    MoveDown,
    AddSource,
    RemoveSource,
}

#[derive(Deserialize)]
pub struct Form {
    pub section: Section,
    pub calendar: Option<String>,
    pub remove_calendar: Option<String>,
    #[serde(default)]
    pub calendar_name: String,
    #[serde(default)]
    pub calendar_color: String,
    pub use_custom_color: Option<String>,
    #[serde(default)]
    pub ics_url: String,
    #[serde(default)]
    pub ics_label: String,
    pub remove_ics: Option<String>,
    pub meal_action: Option<MealAction>,
    pub school_id: Option<String>,
    #[serde(default)]
    pub school_name: String,
    pub school_enabled: Option<String>,
    #[serde(default)]
    pub breakfast_source: String,
    #[serde(default)]
    pub lunch_source: String,
    #[serde(default)]
    pub meal_source: String,
    pub meal_source_id: Option<String>,
    #[serde(flatten)]
    pub display_names: display_names::Form,
    #[serde(default)]
    pub google_ids: String,
    #[serde(default)]
    pub google_token: String,
    pub google_picker: Option<String>,
    pub clear_google_token: Option<String>,
    pub disconnect_google: Option<String>,
    pub background: Option<appearance::Background>,
    pub season: Option<appearance::Season>,
    pub lighting: Option<appearance::Lighting>,
    pub use_custom_calendar_accent: Option<String>,
    pub calendar_accent: Option<String>,
    pub show_calendar_legend: Option<String>,
    pub show_wall_version: Option<String>,
    pub legend_mode: Option<LegendMode>,
    pub legend_entries: Option<String>,
    pub font_header: Option<u8>,
    pub font_calendar: Option<u8>,
    pub font_sidebar: Option<u8>,
    pub font_school_menus: Option<u8>,
    pub display_mode: Option<appearance::DisplayMode>,
    pub wrap_event_titles: Option<String>,
    pub sidebar_today: Option<String>,
    pub sidebar_upcoming: Option<String>,
    pub sidebar_calendar_chores: Option<String>,
    pub sidebar_calendar_rewards: Option<String>,
    pub sidebar_agenda_today: Option<String>,
    pub sidebar_agenda_upcoming: Option<String>,
    pub sidebar_agenda_chores: Option<String>,
    pub sidebar_agenda_rewards: Option<String>,
    pub sidebar_order: Option<SidebarOrder>,
    pub sidebar_lookahead: Option<u8>,
    pub sidebar_show_elapsed: Option<String>,
    pub weather_mode: Option<WeatherMode>,
    pub weather_provider: Option<WeatherProvider>,
    pub temperature_unit: Option<TemperatureUnit>,
    pub postal_country: Option<String>,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub user_agent: String,
}

impl Form {
    fn calendar_accent(&self) -> Result<Option<Option<CalendarColor>>, &'static str> {
        match (
            self.use_custom_calendar_accent.is_some(),
            &self.calendar_accent,
        ) {
            (false, None) => Ok(None),
            (false, Some(_)) => Ok(Some(None)),
            (true, color) => color
                .clone()
                .and_then(|color| CalendarColor::try_from(color).ok())
                .map(|color| Some(Some(color)))
                .ok_or("Choose a valid calendar accent color."),
        }
    }

    fn legend_entries(&self) -> Result<Option<Vec<LegendEntry>>, &'static str> {
        let Some(raw) = &self.legend_entries else {
            return Ok(None);
        };
        let mut entries: Vec<LegendEntry> =
            serde_json::from_str(raw).map_err(|_| "Choose a valid color for each legend label.")?;
        for entry in &mut entries {
            entry.label = entry.label.trim().to_owned();
            if entry.label.is_empty()
                || entry.label.chars().count() > 80
                || entry.label.chars().any(char::is_control)
            {
                return Err("Enter a legend label of up to 80 characters on one line.");
            }
        }
        Ok(Some(entries))
    }

    fn meal_change(&self) -> Result<meals::Edit, &'static str> {
        fn source(value: &str) -> Result<Option<SourceId>, &'static str> {
            if value.is_empty() {
                return Ok(None);
            }
            serde_json::from_str(value)
                .map(Some)
                .map_err(|_| "Choose a calendar source.")
        }

        let school_id = || {
            self.school_id
                .clone()
                .filter(|id| !id.is_empty())
                .ok_or("Invalid school menu.")
        };
        let action = self.meal_action.ok_or("Choose a school menu action.")?;
        match action {
            MealAction::Remove => school_id().map(meals::Edit::Remove),
            MealAction::MoveUp => school_id().map(meals::Edit::MoveUp),
            MealAction::MoveDown => school_id().map(meals::Edit::MoveDown),
            MealAction::Add | MealAction::Save => {
                let name = calendar_name(&self.school_name)?;
                if matches!(action, MealAction::Add) && name.is_none() {
                    return Err("Enter a school name.");
                }
                let school = meals::School {
                    id: if matches!(action, MealAction::Add) {
                        meals::School::new_id()?
                    } else {
                        school_id()?
                    },
                    name: name.unwrap_or_default(),
                    enabled: self.school_enabled.is_some(),
                    breakfast: source(&self.breakfast_source)?,
                    lunch: source(&self.lunch_source)?,
                };
                Ok(if matches!(action, MealAction::Add) {
                    meals::Edit::Add(school)
                } else {
                    meals::Edit::Update(school)
                })
            }
            MealAction::AddSource => {
                meals::Source::parse(&self.meal_source).map(meals::Edit::AddSource)
            }
            MealAction::RemoveSource => self
                .meal_source_id
                .as_deref()
                .and_then(|raw| serde_json::from_str(raw).ok())
                .map(meals::Edit::RemoveSource)
                .ok_or("Invalid meal feed reference."),
        }
    }

    pub async fn change(&self, current_weather: &Weather) -> Result<Change, &'static str> {
        match self.section {
            Section::Calendar => {
                let source = self
                    .calendar
                    .as_deref()
                    .and_then(|id| serde_json::from_str::<SourceId>(id).ok())
                    .ok_or("Invalid calendar reference.")?;
                if self.remove_calendar.is_some() {
                    return Ok(Change::RemoveCalendar(source));
                }
                let name = calendar_name(&self.calendar_name)?;
                let color = self
                    .use_custom_color
                    .as_ref()
                    .map(|_| CalendarColor::try_from(self.calendar_color.clone()))
                    .transpose()?;
                Ok(Change::UpdateCalendar(CalendarPreference {
                    source,
                    name,
                    color,
                }))
            }
            Section::Ics => {
                if let Some(id) = &self.remove_ics {
                    if id.len() != 64 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                        return Err("Invalid feed reference.");
                    }
                    return Ok(Change::RemoveCalendar(SourceId::Ics(id.clone())));
                }
                let url = subscription_url(&self.ics_url)
                    .ok_or("Enter an HTTPS or webcal calendar subscription URL.")?;
                Ok(Change::AddIcs(IcsSubscription {
                    url: url.to_string(),
                    label: calendar_name(&self.ics_label)?,
                }))
            }
            Section::Meals => Ok(Change::Meals(self.meal_change()?)),
            Section::DisplayNames => Ok(Change::DisplayNames(self.display_names.change()?)),
            Section::Household => Err("Use Household & Chores settings to edit the household."),
            Section::Countdowns => Err("Use Countdown settings to edit countdowns."),
            Section::Google => {
                if self.disconnect_google.is_some() {
                    return Ok(Change::DisconnectGoogle);
                }
                let ids = google_ids(&self.google_ids);
                if ids
                    .iter()
                    .any(|id| id == "primary" || id.contains(char::is_whitespace))
                {
                    return Err("Enter actual Google calendar IDs separated by commas.");
                }
                let token = self.google_token.trim();
                let token = match (self.clear_google_token.is_some(), token.is_empty()) {
                    (true, false) => {
                        return Err("Clear the new token before removing the current token.");
                    }
                    (true, true) => Some(Secret::Cleared),
                    (false, true) => None,
                    (false, false) => {
                        if !token.bytes().all(|byte| byte.is_ascii_graphic()) {
                            return Err("Enter a Google OAuth access token without spaces.");
                        }
                        Some(Secret::Value(token.to_owned()))
                    }
                };
                Ok(Change::Google { ids, token })
            }
            Section::Display => Ok(Change::Display {
                background: self.background.ok_or("Choose a background.")?,
                season: self.season,
                lighting: self.lighting,
                calendar_accent: self.calendar_accent()?,
                show_calendar_legend: self.show_calendar_legend.is_some(),
                show_wall_version: self.show_wall_version.is_some(),
                legend_mode: self.legend_mode,
                legend_entries: self.legend_entries()?,
            }),
            Section::Typography => {
                fn scale(value: Option<u8>) -> Result<appearance::FontScale, &'static str> {
                    value.ok_or(appearance::FontScale::INVALID)?.try_into()
                }

                Ok(Change::Typography(appearance::Typography {
                    header: scale(self.font_header)?,
                    calendar: scale(self.font_calendar)?,
                    sidebar: scale(self.font_sidebar)?,
                    school_menus: scale(self.font_school_menus)?,
                }))
            }
            Section::CalendarLayout => Ok(Change::CalendarLayout {
                display_mode: self.display_mode,
                wrap_event_titles: self.wrap_event_titles.is_some(),
            }),
            Section::Sidebar => {
                let lookahead = self
                    .sidebar_lookahead
                    .filter(|days| (1..=SIDEBAR_MAX_LOOKAHEAD).contains(days))
                    .ok_or("Enter an upcoming lookahead from 1 to 21 days.")?;
                Ok(Change::Sidebar(Sidebar {
                    calendar: SidebarModules {
                        today: self.sidebar_today.is_some(),
                        upcoming: self.sidebar_upcoming.is_some(),
                        chores: self.sidebar_calendar_chores.is_some(),
                        rewards: self.sidebar_calendar_rewards.is_some(),
                    },
                    agenda: SidebarModules {
                        today: self.sidebar_agenda_today.is_some(),
                        upcoming: self.sidebar_agenda_upcoming.is_some(),
                        chores: self.sidebar_agenda_chores.is_some(),
                        rewards: self.sidebar_agenda_rewards.is_some(),
                    },
                    order: self.sidebar_order.unwrap_or_default(),
                    lookahead,
                    show_elapsed: self.sidebar_show_elapsed.is_some(),
                }))
            }
            Section::Weather => {
                let mode = self.weather_mode.ok_or("Choose a weather mode.")?;
                let temperature_unit = self
                    .temperature_unit
                    .unwrap_or(current_weather.temperature_unit);
                if mode != WeatherMode::Forecast {
                    return Ok(Change::Weather(Weather {
                        mode,
                        temperature_unit,
                        ..current_weather.clone()
                    }));
                }

                let provider = self.weather_provider.unwrap_or(current_weather.provider);
                let mut user_agent = current_weather.user_agent.clone();
                if provider == WeatherProvider::Nws {
                    let value = self.user_agent.trim();
                    if HeaderValue::from_str(value).is_err() {
                        return Err("Enter a single-line NWS user agent.");
                    }
                    user_agent = (!value.is_empty()).then(|| value.to_owned());
                }
                let (location, postal_location) = self.weather_location(current_weather).await?;
                Ok(Change::Weather(Weather {
                    mode,
                    provider,
                    temperature_unit,
                    location,
                    postal_location,
                    user_agent,
                }))
            }
        }
    }

    async fn weather_location(
        &self,
        current: &Weather,
    ) -> Result<(Option<Location>, Option<PostalLocation>), &'static str> {
        let raw = self.location.trim();
        if raw.is_empty() {
            return Err("Enter a postal code or latitude and longitude for live weather.");
        }
        if raw.contains(',') {
            let location = raw
                .parse()
                .map_err(|_| "Enter valid latitude and longitude separated by a comma.")?;
            return Ok((Some(location), None));
        }

        let postal = PostalCode::parse(raw, self.postal_country.as_deref().unwrap_or("US"))?;
        if let (Some(saved), Some(location)) = (&current.postal_location, current.location)
            && saved.postal.country == postal.country
            && saved.postal.matches(&postal.code)
        {
            return Ok((Some(location), Some(saved.clone())));
        }
        let (location, name) = weather::lookup_postal_code(&postal).await?;
        Ok((Some(location), Some(PostalLocation { postal, name })))
    }
}

fn calendar_name(raw: &str) -> Result<Option<String>, &'static str> {
    let name = raw.trim();
    if name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err("Enter a calendar name of up to 80 characters.");
    }
    Ok((!name.is_empty()).then(|| name.to_owned()))
}

fn google_ids(input: &str) -> Vec<String> {
    let mut ids: Vec<_> = input
        .split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_legacy_sidebar_visibility_without_reviving_disabled_modules() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rustywall-settings.json");
        let chore_path = dir.path().join("rustywall-chores.json");
        std::fs::write(
            &chore_path,
            r#"{"enabled":true,"stars":true,"sidebar":true}"#,
        )
        .unwrap();

        let untouched = Store::open(path.clone(), Config::default())
            .unwrap()
            .config()
            .sidebar;
        assert!(untouched.calendar.chores && untouched.agenda.chores);
        assert!(
            !untouched.calendar.has_calendar_modules() && !untouched.agenda.has_calendar_modules()
        );

        std::fs::write(&path, r#"{"sidebar":{"today":true,"upcoming":true,"width":27,"order":"upcoming_first","lookahead":12,"show_elapsed":false}}"#).unwrap();
        let mut store = Store::open(path.clone(), Config::default()).unwrap();
        let migrated = store.config().sidebar;
        assert_eq!(
            migrated,
            Sidebar {
                calendar: SidebarModules {
                    today: true,
                    upcoming: true,
                    chores: true,
                    rewards: false,
                },
                agenda: SidebarModules {
                    chores: true,
                    ..SidebarModules::default()
                },
                order: SidebarOrder::UpcomingFirst,
                lookahead: 12,
                show_elapsed: false,
            }
        );
        store
            .save(Change::DisplayMode(appearance::DisplayMode::Agenda))
            .unwrap();
        assert_eq!(
            Store::open(path.clone(), Config::default())
                .unwrap()
                .config()
                .sidebar,
            migrated
        );
        let custom = Sidebar {
            calendar: SidebarModules::default(),
            agenda: SidebarModules {
                today: true,
                upcoming: true,
                chores: false,
                rewards: false,
            },
            ..migrated
        };
        store.save(Change::Sidebar(custom)).unwrap();
        let mut saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(saved["sidebar"].get("width").is_none());
        saved["sidebar"]["width"] = serde_json::json!(28);
        std::fs::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();
        let reopened = Store::open(path, Config::default()).unwrap();
        assert_eq!(reopened.config().sidebar, custom);
        assert!(reopened.chores.data.enabled && reopened.chores.data.stars);
        assert!(reopened.chores.data.legacy_sidebar);
    }

    #[test]
    fn oauth_connection_survives_restart_and_calendar_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let defaults = Config {
            google: Google {
                ids: vec!["existing-calendar".into()],
                token: Some("environment-bearer".into()),
                ..Google::default()
            },
            ..Config::default()
        };
        let connection = oauth::Connection {
            desktop_client: oauth::DesktopClient::parse(
                "example-id.apps.googleusercontent.com",
                "fixture-client-secret",
            )
            .unwrap(),
            refresh_token: "fixture-refresh-token".into(),
        };
        let mut store = Store::open(path.clone(), defaults.clone()).unwrap();
        store
            .save(Change::ConnectGoogle(connection.clone()))
            .unwrap();

        let mut store = Store::open(path.clone(), defaults.clone()).unwrap();
        assert!(store.config().google.oauth.as_ref() == Some(&connection));
        assert!(store.config().google.token.is_none());
        assert_eq!(store.config().google.ids, ["existing-calendar"]);
        assert!(
            !std::fs::read_to_string(&path)
                .unwrap()
                .contains("environment-bearer")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        store
            .save(Change::Google {
                ids: vec!["new-calendar".into()],
                token: None,
            })
            .unwrap();
        store
            .save(Change::RemoveCalendar(SourceId::Google(
                "existing-calendar".into(),
            )))
            .unwrap();
        assert!(store.config().google.oauth.as_ref() == Some(&connection));
        assert_eq!(store.config().google.ids, ["new-calendar"]);

        store.save(Change::DisconnectGoogle).unwrap();
        let reopened = Store::open(path, defaults).unwrap().config();
        assert!(reopened.google.oauth.is_none() && reopened.google.token.is_none());
        assert_eq!(reopened.google.ids, ["new-calendar"]);
    }

    #[tokio::test]
    async fn inactive_forecasts_preserve_saved_live_settings() {
        let current = Weather {
            mode: WeatherMode::Forecast,
            location: Some("42.3, -83.0".parse().unwrap()),
            user_agent: Some("RustyWall test".into()),
            ..Weather::default()
        };
        for (key, mode) in [("off", WeatherMode::Off), ("fixture", WeatherMode::Fixture)] {
            let form: Form = serde_json::from_value(serde_json::json!({
                "section": "weather",
                "weather_mode": key,
                "weather_provider": "open_meteo",
                "temperature_unit": "celsius",
                "location": "invalid, coordinates",
                "user_agent": "invalid\nuser agent"
            }))
            .unwrap();
            let Change::Weather(saved) = form.change(&current).await.unwrap() else {
                panic!("Expected a weather change");
            };
            assert!(
                saved
                    == Weather {
                        mode,
                        temperature_unit: TemperatureUnit::Celsius,
                        ..current.clone()
                    }
            );
        }
    }

    #[test]
    fn existing_weather_settings_default_to_nws_and_fahrenheit() {
        let weather: Weather = serde_json::from_str(
            r#"{"mode":"forecast","location":{"latitude":42.33,"longitude":-83.05},"user_agent":null}"#,
        ).unwrap();
        assert!(weather.provider == WeatherProvider::Nws);
        assert!(weather.temperature_unit == TemperatureUnit::Fahrenheit);
        assert!(weather.postal_location.is_none());
    }

    #[tokio::test]
    async fn reuses_resolved_coordinates_when_saving_the_same_postal_location() {
        let current = Weather {
            mode: WeatherMode::Forecast,
            provider: WeatherProvider::OpenMeteo,
            location: Location::new(51.501, -0.14),
            postal_location: Some(PostalLocation {
                postal: PostalCode::parse("SW1A 1AA", "GB").unwrap(),
                name: "Westminster, England".into(),
            }),
            ..Weather::default()
        };
        let form: Form = serde_json::from_value(serde_json::json!({
            "section": "weather",
            "weather_mode": "forecast",
            "weather_provider": "open_meteo",
            "temperature_unit": "celsius",
            "location": "sw1a1aa",
            "postal_country": "gb",
        }))
        .unwrap();
        let Change::Weather(updated) = form.change(&current).await.unwrap() else {
            panic!()
        };
        assert!(updated.location == current.location);
        assert!(updated.postal_location == current.postal_location);
        assert!(updated.temperature_unit == TemperatureUnit::Celsius);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut store = Store::open(path.clone(), Config::default()).unwrap();
        store.save(Change::Weather(updated.clone())).unwrap();
        let reopened = Store::open(path, Config::default()).unwrap();
        assert!(reopened.config().weather == updated);
    }

    #[tokio::test]
    async fn migrates_a_saved_feed_and_persists_distinct_subscriptions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(
            &path,
            r#"{"ics":{"value":"https://example.test/first.ics"}}"#,
        )
        .unwrap();
        let mut store = Store::open(path.clone(), Config::default()).unwrap();
        let first = store.config().ics[0].source_id().unwrap();

        let add = |url: &'static str, label: &'static str| async move {
            serde_json::from_value::<Form>(serde_json::json!({
                "section": "ics", "ics_url": url, "ics_label": label
            }))
            .unwrap()
            .change(&Weather::default())
            .await
            .unwrap()
        };
        store
            .save(add("webcal://example.test/first.ics#bookmark", "Duplicate").await)
            .unwrap();
        assert_eq!(store.config().ics.len(), 1);
        store
            .save(add("https://example.test/second.ics", "Second calendar").await)
            .unwrap();
        let mut store = Store::open(path.clone(), Config::default()).unwrap();
        let feeds = store.config().ics;
        assert_eq!(feeds.len(), 2);
        assert_eq!(feeds[0].source_id(), Some(first.clone()));
        assert_eq!(feeds[1].label.as_deref(), Some("Second calendar"));

        store.save(Change::RemoveCalendar(first)).unwrap();
        let reopened = Store::open(path, Config::default()).unwrap();
        assert_eq!(
            reopened.config().ics[0].url,
            "https://example.test/second.ics"
        );
        assert_eq!(reopened.config().ics.len(), 1);
    }

    #[test]
    fn removing_a_meal_feed_preserves_its_assignments_when_also_connected_as_a_calendar() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let url = "https://example.test/menu.ics?key=sample";
        let feed = meals::Source::parse(url).unwrap();
        let id = feed.id();
        let defaults = Config {
            ics: vec![IcsSubscription {
                url: url.into(),
                label: None,
            }],
            meals: meals::Config {
                sources: Vec::new(),
                schools: vec![meals::School {
                    id: "school".into(),
                    name: "School".into(),
                    enabled: true,
                    breakfast: None,
                    lunch: Some(id.clone()),
                }],
            },
            ..Config::default()
        };
        let mut store = Store::open(path.clone(), defaults.clone()).unwrap();
        store
            .save(Change::Meals(meals::Edit::AddSource(feed)))
            .unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains(url));
        store
            .save(Change::Meals(meals::Edit::RemoveSource(id.clone())))
            .unwrap();
        let reopened = Store::open(path.clone(), defaults).unwrap().config();
        assert!(reopened.meals.sources.is_empty());
        assert_eq!(reopened.meals.schools[0].lunch.as_ref(), Some(&id));
        assert_eq!(reopened.ics[0].source_id().as_ref(), Some(&id));
        assert!(!std::fs::read_to_string(path).unwrap().contains(url));
    }

    #[test]
    fn a_legacy_disconnection_still_overrides_the_environment_feed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, r#"{"ics":"cleared"}"#).unwrap();
        let defaults = Config {
            ics: vec![IcsSubscription {
                url: "https://example.test/default.ics".to_owned(),
                label: None,
            }],
            ..Config::default()
        };
        assert!(Store::open(path, defaults).unwrap().config().ics.is_empty());
    }
}
