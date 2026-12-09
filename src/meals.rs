use std::path::{Component, Path, PathBuf};

use crate::{
    calendar::DAYS_PER_WEEK,
    feed::{self, SourceId, subscription_url},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{Datelike, Days, NaiveDate};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy)]
pub enum Kind {
    Breakfast,
    Lunch,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Breakfast => "breakfast",
            Self::Lunch => "lunch",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Breakfast => "Breakfast",
            Self::Lunch => "Lunch",
        }
    }

    pub fn school_label(self) -> &'static str {
        match self {
            Self::Breakfast => "School breakfast",
            Self::Lunch => "School lunch",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Local(PathBuf),
    Subscription(String),
}

impl Source {
    pub fn id(&self) -> SourceId {
        match self {
            Self::Local(file) => {
                let file: PathBuf = file
                    .components()
                    .filter(|part| *part != Component::CurDir)
                    .collect();
                SourceId::ics_key(&format!("file:{}", file.display()))
            }
            Self::Subscription(link) => subscription_url(link)
                .map_or_else(|| SourceId::ics_key(link), |url| SourceId::for_ics(&url)),
        }
    }

    pub fn parse(value: &str) -> Result<Self, &'static str> {
        let value = value.trim();
        if let Some(url) = subscription_url(value) {
            return Ok(Self::Subscription(url.to_string()));
        }
        let file = PathBuf::from(value);
        if valid_filename(&file) {
            return Ok(Self::Local(file));
        }
        Err("Enter a relative .ics filename or an HTTPS or webcal subscription URL.")
    }
}

pub fn valid_filename(file: &Path) -> bool {
    file.components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
        && file
            .to_str()
            .is_some_and(|name| !name.contains(['\\', ':']) && !name.chars().any(char::is_control))
        && file
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("ics"))
}

pub fn directory() -> PathBuf {
    std::env::var_os("RUSTYWALL_MEALS_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("./meals"))
}

#[derive(Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(from = "StoredConfig")]
pub struct Config {
    pub schools: Vec<School>,
    #[serde(default)]
    pub sources: Vec<Source>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StoredConfig {
    Collection {
        schools: Vec<School>,
        #[serde(default)]
        sources: Vec<Source>,
    },
    Legacy(LegacySources),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacySources {
    breakfast: Option<Source>,
    lunch: Option<Source>,
}

impl From<StoredConfig> for Config {
    fn from(value: StoredConfig) -> Self {
        match value {
            StoredConfig::Collection { schools, sources } => Self { schools, sources },
            StoredConfig::Legacy(LegacySources { breakfast, lunch }) => {
                let mut config = Self::default();
                if breakfast.is_some() || lunch.is_some() {
                    config.schools.push(School {
                        id: "legacy".into(),
                        name: String::new(),
                        enabled: true,
                        breakfast: breakfast.as_ref().map(Source::id),
                        lunch: lunch.as_ref().map(Source::id),
                    });
                    for source in [breakfast, lunch].into_iter().flatten() {
                        config.add_source(source);
                    }
                }
                config
            }
        }
    }
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct School {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub breakfast: Option<SourceId>,
    pub lunch: Option<SourceId>,
}

impl School {
    pub fn new_id() -> Result<String, &'static str> {
        let mut bytes = [0; 12];
        getrandom::fill(&mut bytes).map_err(|_| "Could not create the school menu.")?;
        Ok(URL_SAFE_NO_PAD.encode(bytes))
    }

    pub fn shown(&self) -> bool {
        self.enabled && (self.breakfast.is_some() || self.lunch.is_some())
    }

    pub fn uses_source(&self, id: &SourceId) -> bool {
        self.breakfast.as_ref() == Some(id) || self.lunch.as_ref() == Some(id)
    }

    pub fn title(&self, index: usize) -> String {
        if self.name.is_empty() {
            format!("School {}", index + 1)
        } else {
            self.name.clone()
        }
    }
}

pub enum Edit {
    Add(School),
    Update(School),
    Remove(String),
    MoveUp(String),
    MoveDown(String),
    AddSource(Source),
    RemoveSource(SourceId),
}

impl Config {
    fn add_source(&mut self, source: Source) {
        let id = source.id();
        if !self.sources.iter().any(|existing| existing.id() == id) {
            self.sources.push(source);
        }
    }

    pub fn apply(&mut self, edit: Edit, is_wall_source: impl FnOnce(&SourceId) -> bool) {
        match edit {
            Edit::Add(school) => self.schools.push(school),
            Edit::Update(school) => {
                if let Some(saved) = self.schools.iter_mut().find(|saved| saved.id == school.id) {
                    *saved = school;
                }
            }
            Edit::Remove(id) => self.schools.retain(|school| school.id != id),
            Edit::MoveUp(id) => {
                if let Some(index) = self.schools.iter().position(|school| school.id == id)
                    && index > 0
                {
                    self.schools.swap(index - 1, index);
                }
            }
            Edit::MoveDown(id) => {
                if let Some(index) = self.schools.iter().position(|school| school.id == id)
                    && index + 1 < self.schools.len()
                {
                    self.schools.swap(index, index + 1);
                }
            }
            Edit::AddSource(source) => self.add_source(source),
            Edit::RemoveSource(id) => {
                let count = self.sources.len();
                self.sources.retain(|source| source.id() != id);
                if self.sources.len() == count || is_wall_source(&id) {
                    return;
                }
                for school in &mut self.schools {
                    for meal in [&mut school.breakfast, &mut school.lunch] {
                        if meal.as_ref() == Some(&id) {
                            *meal = None;
                        }
                    }
                }
            }
        }
    }
}

#[derive(Default)]
pub struct Menus<'a> {
    pub schools: &'a [School],
    pub calendars: &'a [feed::Source],
    pub feeds: &'a [feed::Source],
}

impl Menus<'_> {
    pub fn source(&self, id: Option<&SourceId>) -> Option<&feed::Source> {
        let id = id?;
        self.calendars
            .iter()
            .chain(self.feeds)
            .find(|source| &source.id == id)
    }
}

pub fn school_days(start: NaiveDate) -> [NaiveDate; 5] {
    let mut weekdays = (0..DAYS_PER_WEEK as u64)
        .map(|offset| start + Days::new(offset))
        .filter(|date| is_school_day(*date));
    std::array::from_fn(|_| weekdays.next().expect("five weekdays in a seven-day range"))
}

pub fn is_school_day(date: NaiveDate) -> bool {
    date.weekday().num_days_from_monday() < 5
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_accept_meals_paths_and_normalize_webcal() {
        assert!(matches!(
            Source::parse(" ./menus/lunch.ICS "),
            Ok(Source::Local(path)) if path == Path::new("./menus/lunch.ICS")
        ));
        assert!(matches!(
            Source::parse("webcal://example.test/menu.ics#bookmark"),
            Ok(Source::Subscription(url)) if url == "https://example.test/menu.ics"
        ));
    }

    #[test]
    fn empty_legacy_meals_stay_off() {
        let config: Config = serde_json::from_str(r#"{"breakfast":null,"lunch":null}"#).unwrap();
        assert!(config.schools.is_empty() && config.sources.is_empty());
    }
}
