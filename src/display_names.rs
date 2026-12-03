use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::feed::SourceId;

pub const NAME_LIMIT: usize = 200;
const TITLE_FIELD: &str = "display-name.";

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(transparent)]
pub struct Mappings(pub Vec<CalendarNames>);

#[derive(Clone, Deserialize, Serialize)]
pub struct CalendarNames {
    pub source: SourceId,
    pub calendar: String,
    pub titles: BTreeMap<String, String>,
}

#[derive(Deserialize, Serialize)]
pub struct CalendarReference {
    pub source: SourceId,
    pub calendar: String,
}

pub fn input_name(original: &str, saved: Option<&str>) -> String {
    let reference =
        serde_json::to_string(&(original, saved)).expect("serializable title reference");
    format!("{TITLE_FIELD}{reference}")
}

impl Mappings {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, source: &SourceId, original: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|rules| &rules.source == source)?
            .titles
            .get(original)
            .map(String::as_str)
    }

    pub fn resolve<'a>(&'a self, source: &SourceId, original: &'a str) -> &'a str {
        self.get(source, original).unwrap_or(original)
    }

    pub fn apply(&mut self, Change { calendar, edits }: Change) {
        let CalendarReference { source, calendar } = calendar;
        if let Some(saved) = self.0.iter_mut().find(|saved| saved.source == source) {
            for (original, name) in edits {
                if let Some(name) = name {
                    saved.titles.insert(original, name);
                } else {
                    saved.titles.remove(&original);
                }
            }
            saved.calendar = calendar;
            self.0.retain(|saved| !saved.titles.is_empty());
        } else {
            let titles: BTreeMap<_, _> = edits
                .into_iter()
                .filter_map(|(original, name)| Some((original, name?)))
                .collect();
            if !titles.is_empty() {
                self.0.push(CalendarNames {
                    source,
                    calendar,
                    titles,
                });
            }
        }
    }
}

pub struct Change {
    calendar: CalendarReference,
    edits: BTreeMap<String, Option<String>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Form {
    name_calendar: String,
    #[serde(flatten)]
    fields: BTreeMap<String, String>,
}

impl Form {
    pub fn change(&self) -> Result<Change, &'static str> {
        let calendar = serde_json::from_str(&self.name_calendar)
            .map_err(|_| "Invalid display name calendar.")?;
        let mut edits = BTreeMap::new();
        for (field, value) in &self.fields {
            let Some(reference) = field.strip_prefix(TITLE_FIELD) else {
                continue;
            };
            let (original, saved): (String, Option<String>) =
                serde_json::from_str(reference).map_err(|_| "Invalid original title.")?;
            let name = value.trim();
            if name.chars().count() > NAME_LIMIT || name.chars().any(char::is_control) {
                return Err("Enter a display name of up to 200 characters on one line.");
            }
            let name = (!name.is_empty()).then(|| name.to_owned());
            // A row the user left alone should not overwrite another save.
            if name != saved && edits.insert(original, name).is_some() {
                return Err("Each original title can only be edited once per save.");
            }
        }
        Ok(Change { calendar, edits })
    }
}
