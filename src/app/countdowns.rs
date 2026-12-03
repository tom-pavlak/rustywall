use chrono::{DateTime, Local};
use leptos::prelude::*;

use crate::{
    calendar::EventId,
    countdown::{self, DisplayCountdown, Presentation, Remaining, Selection, Selections, Upcoming},
    display_names::Mappings,
    feed::{Snapshot, Source},
};

use super::{
    icons::{Icon, icon},
    settings::{CountdownSearch, add_item, disclosure},
};

const PAGE_SIZE: usize = 50;

pub(super) fn panel(
    countdowns: &[DisplayCountdown<'_>],
    now: DateTime<Local>,
    names: &Mappings,
) -> Option<impl IntoView + use<>> {
    (!countdowns.is_empty()).then(|| {
        view! {
            <div class="board-countdowns">
                <ul class="countdown-list" aria-label="Countdowns">
                    {countdowns.iter().map(|item| view! {
                        <li>{tile(
                            item.presentation.title(names.resolve(item.source, &item.upcoming.event.title)),
                            item.presentation.emoji.as_deref(),
                            item.upcoming.remaining(now.date_naive()),
                        )}</li>
                    }).collect_view()}
                </ul>
            </div>
        }
    })
}

fn tile(title: &str, emoji: Option<&str>, remaining: Remaining) -> impl IntoView + use<> {
    let title = title.to_owned();
    let tooltip = title.clone();
    let hide_emoji = emoji.is_none();
    let emoji = emoji.map(str::to_owned);
    let (value, has_unit) = match remaining {
        Remaining::Days(days) => (days.to_string(), true),
        word => (word.to_string(), false),
    };
    view! {
        <div class="countdown">
            <span class="countdown-emoji" aria-hidden="true" hidden=hide_emoji>{emoji}</span>
            <div class="countdown-text">
                <span class="countdown-value" class:countdown-word=!has_unit>
                    {value}{has_unit.then(|| view! { " " <span class="countdown-unit">"days"</span> })}
                </span>
                <span class="countdown-title" title=tooltip>{title}</span>
            </div>
        </div>
    }
}

pub(super) fn settings(
    sources: &[Source],
    selections: &Selections,
    now: DateTime<Local>,
    search: CountdownSearch,
    names: &Mappings,
) -> impl IntoView + use<> {
    let CountdownSearch { query, page, open } = search;
    let search = query.trim().to_lowercase();
    let horizon = countdown::discovery_end(now.date_naive());
    let mut upcoming: Vec<_> = sources
        .iter()
        .flat_map(|source| {
            let events = match &source.snapshot {
                Snapshot::Loaded { data, .. } => data.occurrences.as_slice(),
                _ => &[],
            };
            let source_matches = source.name().to_lowercase().contains(&search);
            events
                .iter()
                .filter(|event| {
                    source_matches
                        || event.title.to_lowercase().contains(&search)
                        || names
                            .resolve(&source.id, &event.title)
                            .to_lowercase()
                            .contains(&search)
                })
                .filter_map(|event| Some((source, Upcoming::at(event, &now)?, event.id.as_ref()?)))
                .filter(|(_, item, _)| item.date < horizon)
                .collect::<Vec<_>>()
        })
        .collect();
    upcoming.sort_by(|(source_a, a, _), (source_b, b, _)| {
        a.sort_key()
            .cmp(&b.sort_key())
            .then_with(|| source_a.id.cmp(&source_b.id))
    });
    let last_page = upcoming.len().saturating_sub(1) / PAGE_SIZE;
    let page = page.min(last_page);
    let page_link = |page: usize| {
        let mut params = reqwest::Url::parse("https://localhost/settings").unwrap();
        params
            .query_pairs_mut()
            .append_pair("q", &query)
            .append_pair("page", &page.to_string())
            .append_pair("browse", "true");
        format!("/settings?{}#countdown-picker", params.query().unwrap())
    };
    let mut selected: Vec<_> = selections
        .iter()
        .map(|(selection, presentation)| {
            let source = sources.iter().find(|source| source.id == selection.source);
            let item = source.and_then(|source| countdown::resolve(selection, source, &now));
            (selection, presentation, source, item)
        })
        .collect();
    selected.sort_by(|(key_a, a, _, event_a), (key_b, b, _, event_b)| {
        a.order_key()
            .cmp(&b.order_key())
            .then_with(|| event_a.is_none().cmp(&event_b.is_none()))
            .then_with(|| {
                event_a
                    .as_ref()
                    .map(Upcoming::sort_key)
                    .cmp(&event_b.as_ref().map(Upcoming::sort_key))
            })
            .then_with(|| key_a.cmp(key_b))
    });

    view! {
        <div class="settings-group">
            {selections.is_empty().then(|| view! { <p>"No countdowns selected."</p> })}
            <ul class="settings-list">
                {selected.into_iter().map(|(selection, presentation, source, item)| {
                    selected_row(selection, presentation, source, item, &now, names)
                }).collect_view()}
            </ul>
            {(!selections.is_empty()).then(|| view! {
                <datalist id="countdown-emojis">
                    <option value="🎉">"Celebration"</option>
                    <option value="🎂">"Birthday"</option>
                    <option value="🎄">"Christmas"</option>
                    <option value="❄️">"Snow"</option>
                    <option value="🎃">"Halloween"</option>
                    <option value="✈️">"Travel"</option>
                    <option value="🏖️">"Beach"</option>
                    <option value="⚽">"Soccer"</option>
                    <option value="⭐">"Star"</option>
                    <option value="🎁">"Gift"</option>
                </datalist>
                <script inner_html=include_str!("countdown-preview.js")></script>
            })}
        </div>
        {add_item("Add countdown", view! {
            <div class="settings-event-picker">
            <form class="settings-search" method="get" action="/settings#countdown-picker" role="search">
                <input type="hidden" name="browse" value="true"/>
                <label class="settings-field">
                    "Event or calendar"
                    <input id="event-search" type="search" name="q" value=query.clone() maxlength="200"/>
                </label>
                <div class="settings-actions">
                    <button type="submit" class="settings-secondary">"Search"</button>
                    <button type="button" data-close-editor hidden>"Cancel"</button>
                </div>
            </form>
            {sources.is_empty().then(|| view! { <p>"Connect a calendar to choose events."</p> })}
            {sources.iter()
                .filter(|source| !matches!(source.snapshot, Snapshot::Loaded { problem: None, .. }))
                .map(|source| view! {
                    <p class="settings-status">{source.name().to_owned()}{" · "}{source.status()}</p>
                }).collect_view()}
            {(!sources.is_empty() && upcoming.is_empty()).then(|| view! { <p>"No upcoming events found."</p> })}
            <ul class="settings-events">
                {upcoming.into_iter().skip(page * PAGE_SIZE).take(PAGE_SIZE).map(|(source, item, id)| {
                    event_row(source, item, id, selections, names)
                }).collect_view()}
            </ul>
            {(last_page > 0).then(|| view! {
                <nav class="settings-actions" aria-label="More events">
                    {(page > 0).then(|| view! { <a class="settings-button" href=page_link(page - 1)>"Previous"</a> })}
                    {(page < last_page).then(|| view! { <a class="settings-button" href=page_link(page + 1)>"Next"</a> })}
                </nav>
            })}
            </div>
        }, Some("countdown-picker"), open)}
    }
}

fn selected_row(
    selection: &Selection,
    presentation: &Presentation,
    source: Option<&Source>,
    item: Option<Upcoming<'_>>,
    now: &DateTime<Local>,
    names: &Mappings,
) -> impl IntoView + use<> {
    let event_title = item
        .as_ref()
        .map(|item| {
            names
                .resolve(&selection.source, &item.event.title)
                .to_owned()
        })
        .or_else(|| {
            let Snapshot::Loaded { data, .. } = &source?.snapshot else {
                return None;
            };
            data.occurrences
                .iter()
                .filter(|event| event.id.as_ref().is_some_and(|id| selection.matches(id)))
                .max_by_key(|event| event.start)
                .map(|event| names.resolve(&selection.source, &event.title).to_owned())
        })
        .unwrap_or_else(|| "Unavailable event".into());
    let title = presentation.title(&event_title).to_owned();
    let label = match (selection.every_occurrence, &selection.event.occurrence) {
        (true, _) => Some("Every occurrence"),
        (false, Some(_)) => Some("This occurrence"),
        _ => None,
    };
    let calendar = source
        .map(Source::name)
        .unwrap_or_else(|| selection.source.kind())
        .to_owned();
    let offline = match source.map(|source| &source.snapshot) {
        None => Some("Calendar disconnected"),
        Some(Snapshot::Loading) => Some("Loading calendar"),
        Some(Snapshot::Unavailable(_)) => Some("Calendar unavailable"),
        Some(Snapshot::Loaded {
            problem: Some(_), ..
        }) => Some("Calendar offline"),
        _ => None,
    };
    let status = offline.or_else(|| item.is_none().then_some("No upcoming occurrence"));
    let preview = item
        .as_ref()
        .map_or(Remaining::Days(18), |item| item.remaining(now.date_naive()));
    view! {
        <li>
            {disclosure("settings-disclosure", view! {
                <span class="settings-row-text">
                    <span class="settings-row-title">{title.clone()}</span>
                    <span class="settings-detail">
                        {calendar}
                        {item.map(|item| view! { " · " {event_date(item, false)} })}
                        {label.map(|label| format!(" · {label}"))}
                        {status.map(|status| format!(" · {status}"))}
                    </span>
                </span>
            }, view! {
                {appearance_form(selection, presentation, &event_title, &title, preview)}
            })}
        </li>
    }
}

fn appearance_form(
    selection: &Selection,
    presentation: &Presentation,
    event_title: &str,
    title: &str,
    remaining: Remaining,
) -> impl IntoView + use<> {
    let reference = serde_json::to_string(selection).expect("serializable event reference");
    let edit_label = format!("Edit appearance · {title}");
    let event_title = event_title.to_owned();
    let placeholder = event_title.clone();
    let display_name = presentation.display_name.clone().unwrap_or_default();
    let emoji = presentation.emoji.clone().unwrap_or_default();
    let order = presentation
        .order
        .map_or_else(String::new, |order| order.to_string());
    view! {
        <form class="countdown-appearance-form" method="post" action="/settings/countdowns"
            data-event-title=event_title aria-label=edit_label>
            <input type="hidden" name="selection" value=reference/>
            <div class="countdown-fields">
                <label class="settings-field">
                    "Display name"
                    <input name="display_name" value=display_name placeholder=placeholder
                        maxlength=countdown::NAME_LIMIT.to_string()/>
                </label>
                <label class="settings-field">
                    "Emoji"
                    <input name="emoji" value=emoji list="countdown-emojis" autocomplete="off"
                        maxlength=countdown::EMOJI_LIMIT.to_string()/>
                    <small class="settings-detail">"Choose or paste an emoji."</small>
                </label>
                <label class="settings-field">
                    "Display order"
                    <input type="number" name="order" value=order min="1" max=u32::MAX.to_string()
                        step="1" placeholder="By date"/>
                    <small class="settings-detail">"Lower numbers appear first. Blank uses event date."</small>
                </label>
            </div>
            <figure class="countdown-preview">
                <figcaption class="settings-detail">"Preview"</figcaption>
                {tile(title, presentation.emoji.as_deref(), remaining)}
            </figure>
            <div class="settings-actions">
                <button type="submit" name="action" value="edit">"Save countdown"</button>
                <button type="submit" name="action" value="remove" class="settings-destructive" formnovalidate
                    data-confirm="Remove this countdown from the wall? The calendar event stays in its calendar.">{icon(Icon::Trash)}"Remove countdown"</button>
            </div>
        </form>
    }
}

fn event_row(
    source: &Source,
    item: Upcoming<'_>,
    id: &EventId,
    selections: &Selections,
    names: &Mappings,
) -> impl IntoView + use<> {
    let recurring = id.occurrence.is_some();
    let specific = Selection::new(&source.id, id.clone(), false);
    let series = Selection::new(&source.id, id.clone(), true);
    let title = names.resolve(&source.id, &item.event.title).to_owned();
    view! {
        <li class="settings-event">
            <div>
                <strong>{title.clone()}</strong>
                <div class="settings-detail">{source.name().to_owned()}{" · "}{event_date(item, true)}</div>
            </div>
            <div class="settings-actions">
                {if selections.contains_key(&specific) {
                    view! { <span class="settings-detail">{if recurring { "This occurrence selected" } else { "Selected" }}</span> }.into_any()
                } else {
                    selection_button(&specific, if recurring { "This occurrence" } else { "Add countdown" }, &title).into_any()
                }}
                {recurring.then(|| {
                    if selections.contains_key(&series) {
                        view! { <span class="settings-detail">"Every occurrence selected"</span> }.into_any()
                    } else {
                        selection_button(&series, "Every occurrence", &title).into_any()
                    }
                })}
            </div>
        </li>
    }
}

fn event_date(item: Upcoming<'_>, weekday: bool) -> impl IntoView + use<> {
    let format = if weekday {
        "%a, %b %-d, %Y"
    } else {
        "%b %-d, %Y"
    };
    let mut label = item.date.format(format).to_string();
    if let Some(time) = item.time {
        label.push_str(&time.format(" · %-I:%M %p").to_string());
    }
    view! { <time datetime=item.date.to_string()>{label}</time> }
}

fn selection_button(
    selection: &Selection,
    label: &'static str,
    title: &str,
) -> impl IntoView + use<> {
    let value = serde_json::to_string(selection).expect("serializable event reference");
    let accessible = format!("{label} · {title}");
    view! {
        <form method="post" action="/settings/countdowns">
            <input type="hidden" name="selection" value=value/>
            <button type="submit" name="action" value="add" aria-label=accessible>{icon(Icon::Plus)}{label}</button>
        </form>
    }
}
