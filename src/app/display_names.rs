use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use leptos::prelude::*;
use reqwest::Url;
use serde::Deserialize;

use crate::{
    display_names::{CalendarReference, Mappings, NAME_LIMIT, input_name},
    feed::{Source, SourceId},
    settings::Section,
};

use super::{
    icons::{Icon, icon},
    settings::{Feedback, notice},
};

const PAGE_SIZE: usize = 50;

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Browse {
    name_source: String,
    name_q: String,
    name_page: usize,
}

impl Browse {
    pub fn active(&self) -> bool {
        !self.name_source.is_empty() || !self.name_q.is_empty() || self.name_page > 0
    }

    pub fn for_source(id: &SourceId) -> Self {
        Self {
            name_source: reference(id),
            ..Self::default()
        }
    }

    fn query(&self, page: usize, saved: bool) -> String {
        let mut url = Url::parse("https://localhost/settings").unwrap();
        let mut query = url.query_pairs_mut();
        if !self.name_source.is_empty() {
            query.append_pair("name_source", &self.name_source);
        }
        if !self.name_q.is_empty() {
            query.append_pair("name_q", &self.name_q);
        }
        if page > 0 {
            query.append_pair("name_page", &page.to_string());
        }
        if saved {
            query.append_pair("saved", "displaynames");
        }
        drop(query);
        url.query().unwrap_or_default().to_owned()
    }

    pub fn link(&self) -> String {
        format!(
            "/settings?{}#display-names",
            self.query(self.name_page, false)
        )
    }

    pub fn saved_url(&self) -> String {
        format!(
            "/settings?{}#display-names",
            self.query(self.name_page, true)
        )
    }
}

pub fn section(
    calendars: &[Source],
    meals: &[Source],
    mappings: &Mappings,
    mut search: Browse,
    feedback: Option<Feedback>,
) -> impl IntoView + use<> {
    let mut seen = BTreeSet::new();
    let sources: Vec<_> = calendars
        .iter()
        .chain(meals)
        .filter(|source| seen.insert(&source.id))
        .collect();
    let choices: Vec<_> = sources
        .iter()
        .map(|source| (&source.id, source.name()))
        .chain(
            mappings
                .0
                .iter()
                .filter(|saved| !seen.contains(&saved.source))
                .map(|saved| (&saved.source, saved.calendar.as_str())),
        )
        .collect();
    let requested = serde_json::from_str::<SourceId>(&search.name_source).ok();
    let selected = choices
        .iter()
        .copied()
        .find(|(id, _)| Some(*id) == requested.as_ref())
        .or_else(|| choices.first().copied());
    if let Some((id, _)) = selected {
        search.name_source = reference(id);
    }
    search.name_q = search.name_q.chars().take(200).collect();
    let query = search.name_q.clone();

    view! {
        {notice(feedback, Section::DisplayNames)}
        {if let Some((id, name)) = selected {
            let source = sources.iter().find(|source| source.id == *id).copied();
            view! {
                <p class="settings-detail">"A saved name applies to matching titles in this calendar. Leave a field blank to use the original title."</p>
                <form id="display-name-filter" class="settings-search display-name-search" method="get" action="/settings#display-names" role="search">
                    <label class="settings-field">
                        "Calendar"
                        <select name="name_source">
                            {choices.into_iter().map(|(choice, label)| view! {
                                <option value=reference(choice) selected=choice == id>{label.to_owned()}</option>
                            }).collect_view()}
                        </select>
                    </label>
                    <label class="settings-field">
                        "Filter titles"
                        <input type="search" name="name_q" value=query maxlength="200"/>
                    </label>
                    <button type="submit" class="settings-secondary">"Search"</button>
                </form>
                {editor(id, name, source, mappings, search)}
                <script inner_html=include_str!("display-name-fields.js")></script>
            }.into_any()
        } else {
            view! { <p>"Connect a calendar or school meal source to edit display names."</p> }.into_any()
        }}
    }
}

fn editor(
    id: &SourceId,
    calendar: &str,
    source: Option<&Source>,
    mappings: &Mappings,
    mut search: Browse,
) -> impl IntoView + use<> {
    let mut titles = BTreeMap::new();
    if let Some(data) = source.and_then(Source::data) {
        for event in &data.occurrences {
            if !event.title.is_empty() {
                let date = event.start.local().0;
                titles
                    .entry(event.title.as_str())
                    .and_modify(|first: &mut Option<NaiveDate>| *first = (*first).min(Some(date)))
                    .or_insert(Some(date));
            }
        }
    }
    if let Some(saved) = mappings.0.iter().find(|saved| saved.source == *id) {
        for original in saved.titles.keys() {
            titles.entry(original.as_str()).or_insert(None);
        }
    }
    let term = search.name_q.trim().to_lowercase();
    let mut rows: Vec<_> = titles
        .into_iter()
        .filter_map(|(original, date)| {
            let saved = mappings.get(id, original);
            (original.to_lowercase().contains(&term)
                || saved.is_some_and(|name| name.to_lowercase().contains(&term)))
            .then_some((date, original, saved))
        })
        .collect();
    rows.sort_by_key(|(date, title, _)| (date.is_none(), *date, *title));
    let last_page = rows.len().saturating_sub(1) / PAGE_SIZE;
    search.name_page = search.name_page.min(last_page);
    let page = search.name_page;
    let page_url = |page| format!("/settings?{}#display-names", search.query(page, false));
    let action = format!("/settings/configuration?{}", search.query(page, false));
    let calendar = reference(&CalendarReference {
        source: id.clone(),
        calendar: calendar.to_owned(),
    });

    if rows.is_empty() {
        return view! { <p>"No matching titles."</p> }.into_any();
    }
    view! {
        <form id="display-name-fields" method="post" action=action>
            <input type="hidden" name="section" value="displaynames"/>
            <input type="hidden" name="name_calendar" value=calendar/>
            <table class="display-name-table">
                <thead><tr><th scope="col">"Original title"</th><th scope="col">"Display name"</th></tr></thead>
                <tbody>
                    {rows.into_iter().skip(page * PAGE_SIZE).take(PAGE_SIZE)
                        .map(|(_, original, saved)| name_row(original, saved)).collect_view()}
                </tbody>
            </table>
            <div class="settings-actions display-name-save">
                <button type="submit">"Save display names"</button>
            </div>
        </form>
        {(last_page > 0).then(|| view! {
            <nav class="settings-actions" aria-label="More display names">
                {(page > 0).then(|| view! { <a class="settings-button" href=page_url(page - 1)>"Previous"</a> })}
                {(page < last_page).then(|| view! { <a class="settings-button" href=page_url(page + 1)>"Next"</a> })}
            </nav>
        })}
    }.into_any()
}

fn name_row(original: &str, saved: Option<&str>) -> impl IntoView + use<> {
    let label = format!("Display name for {original}");
    let restore = format!("Restore original title for {original}");
    let field = input_name(original, saved);
    let original = original.to_owned();
    let saved = saved.unwrap_or_default().to_owned();
    view! {
        <tr>
            <th scope="row">{original}</th>
            <td>
                <div class="display-name-field">
                    <input type="text" name=field value=saved.clone() placeholder="Original title"
                        maxlength=NAME_LIMIT aria-label=label data-display-name/>
                    <button type="button" class="display-name-reset" data-reset-name
                        aria-label=restore.clone() title=restore hidden=saved.is_empty()>
                        {icon(Icon::Reset)}
                    </button>
                </div>
            </td>
        </tr>
    }
}

fn reference(value: &impl serde::Serialize) -> String {
    serde_json::to_string(value).expect("serializable display-name reference")
}
