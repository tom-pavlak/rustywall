use std::collections::BTreeSet;

use chrono::{DateTime, Local};
use leptos::prelude::*;

use crate::{
    appearance::{Background, DisplayMode, FontScale, Lighting, Season, Typography},
    calendar::DEFAULT_FEED_COLOR,
    countdown::Selections,
    feed::{Snapshot, Source, SourceId},
    google::api::Calendar,
    meals::{self, School},
    settings::{
        Config, LegendEntry, LegendMode, SIDEBAR_MAX_LOOKAHEAD, Section, Sidebar, SidebarModules,
        SidebarOrder, TemperatureUnit, Weather, WeatherMode, WeatherProvider,
    },
    weather::Snapshot as WeatherSnapshot,
};

use super::{
    countdowns, display_names,
    icons::{Icon, icon},
};

#[derive(Clone, Copy)]
pub struct Feedback {
    pub section: Section,
    pub message: &'static str,
    pub error: bool,
}

pub struct CountdownSearch {
    pub query: String,
    pub page: usize,
    pub open: bool,
}

pub fn page(
    config: &Config,
    household: &crate::chores::Household,
    sources: &[Source],
    meal_sources: &[Source],
    forecast: &WeatherSnapshot,
    google_calendars: Option<&Result<Vec<Calendar>, String>>,
    selections: &Selections,
    now: DateTime<Local>,
    search: CountdownSearch,
    names_search: display_names::Browse,
    feedback: Option<Feedback>,
    requested_panel: Option<&str>,
) -> impl IntoView + use<> {
    let zone = now.format("UTC%:z").to_string();
    let active = feedback
        .map(|feedback| match feedback.section {
            Section::Calendar | Section::Google | Section::Ics => "calendars",
            Section::CalendarLayout => "calendar-layout",
            Section::Meals => "school-meals",
            Section::DisplayNames => "display-names",
            Section::Display | Section::Typography => "display",
            Section::Sidebar => "sidebar",
            Section::Weather => "weather",
            Section::Countdowns => "countdowns",
            Section::Household => "household",
        })
        .or(requested_panel)
        .or_else(|| google_calendars.is_some().then_some("calendars"))
        .or_else(|| names_search.active().then_some("display-names"))
        .or_else(|| search.open.then_some("countdowns"));
    let open = |id| active == Some(id);
    let weather_summary = match config.weather.mode {
        WeatherMode::Off => "Off".to_owned(),
        WeatherMode::Fixture => "Sample forecast".to_owned(),
        WeatherMode::Forecast => {
            let provider = match config.weather.provider {
                WeatherProvider::Nws => "NWS",
                WeatherProvider::OpenMeteo => "Open-Meteo",
            };
            format!(
                "Live forecast · {provider} · {}",
                config.weather.temperature_unit.name()
            )
        }
    };
    let sidebar_summary = format!(
        "Calendar: {} · Agenda: {}",
        sidebar_modules_summary(
            config.sidebar.calendar,
            config.sidebar.order,
            household.available(),
            household.has_reward_goals()
        ),
        sidebar_modules_summary(
            config.sidebar.agenda,
            config.sidebar.order,
            household.available(),
            household.has_reward_goals()
        ),
    );
    let saved_names = config
        .display_names
        .0
        .iter()
        .map(|calendar| calendar.titles.len())
        .sum();
    view! {
        <!DOCTYPE html>
        <html lang="en">
            <head>
                <meta charset="utf-8"/>
                <meta name="viewport" content="width=device-width, initial-scale=1"/>
                <title>"Settings · RustyWall"</title>
                {super::favicons(true)}
                <link rel="stylesheet" href="/style.css"/>
                <link rel="stylesheet" href="/settings/style.css"/>
            </head>
            <body class="settings">
                <main class="settings-content">
                    <header class="settings-header">
                        <a class="settings-button settings-icon-button" href="/" aria-label="Back to display" title="Back to display">
                            {icon(Icon::Back)}
                        </a>
                        <h1>"RustyWall settings"</h1>
                    </header>
                    {accordion("calendars", "Calendar sources", calendar_summary(sources, meal_sources.len()), Icon::Calendar,
                        open("calendars"), calendars(config, sources, google_calendars, feedback))}
                    {accordion("calendar-layout", "Calendar layout",
                        match config.display_mode {
                            DisplayMode::Agenda => "Weekly agenda",
                            DisplayMode::Calendar => "Four-week calendar",
                        }.into(),
                        Icon::Display, open("calendar-layout"), calendar_layout(config, feedback))}
                    {accordion("weather", "Weather", weather_summary, Icon::Sun,
                        open("weather"), weather(&config.weather, forecast, feedback))}
                    {accordion("display", "Appearance", appearance_summary(config), Icon::Appearance,
                        open("display"), display(config, sources, zone, now, feedback))}
                    {accordion("countdowns", "Countdowns", count(selections.len(), "countdown", "countdowns"), Icon::Timer,
                        open("countdowns"), view! {
                            {notice(feedback, Section::Countdowns)}
                            {countdowns::settings(sources, selections, now, search, &config.display_names)}
                        })}
                    {accordion("sidebar", "Sidebar", sidebar_summary, Icon::Sidebar,
                        open("sidebar"), sidebar(config.sidebar, household.available(), household.rewards_enabled(), feedback))}
                    {accordion("household", "Household & chores",
                        if household.enabled { count(household.members.len(), "member", "members") } else { "Off".into() },
                        Icon::Chores, open("household"), view! {
                            {notice(feedback, Section::Household)}
                            {super::chores::settings(household)}
                        })}
                    {accordion("school-meals", "School menus", school_summary(&config.meals.schools), Icon::Utensils,
                        open("school-meals"), school_meals(&config.meals, sources, meal_sources, feedback))}
                    {accordion("display-names", "Display names", count(saved_names, "saved name", "saved names"), Icon::Text,
                        open("display-names"), display_names::section(sources, meal_sources, &config.display_names, names_search, feedback))}
                    <footer class="app-version">{concat!("RustyWall v", env!("CARGO_PKG_VERSION"))}</footer>
                </main>
                <dialog class="settings-confirm" aria-labelledby="settings-confirm-title" aria-describedby="settings-confirm-description">
                    <h2 id="settings-confirm-title">"Confirm change"</h2>
                    <p id="settings-confirm-description"></p>
                    <form method="dialog" class="settings-actions">
                        <button value="cancel" autofocus>"Cancel"</button>
                        <button value="confirm">"Continue"</button>
                    </form>
                </dialog>
                <script inner_html=include_str!("settings-accordion.js")></script>
                <script inner_html=include_str!("settings-forms.js")></script>
            </body>
        </html>
    }
}

fn accordion<V: IntoView + 'static>(
    id: &'static str,
    title: &'static str,
    description: String,
    glyph: Icon,
    open: bool,
    body: V,
) -> impl IntoView + use<V> {
    view! {
        <details id=id class="settings-section" open=open>
            <summary>
                <h2 class="settings-section-label">
                    <span class="settings-section-icon">{icon(glyph)}</span>
                    <span class="settings-section-title">
                        <span>{title}</span>
                        <span class="settings-detail">{description}</span>
                    </span>
                    <span class="settings-section-chevron">{icon(Icon::Chevron)}</span>
                </h2>
            </summary>
            <div class="settings-section-body">{body.into_any()}</div>
        </details>
    }
}

pub(super) fn disclosure(
    class: &'static str,
    summary: impl IntoView,
    body: impl IntoView,
) -> AnyView {
    view! {
        <details class=class>
            <summary>
                {summary.into_any()}
                <span class="settings-chevron">{icon(Icon::Chevron)}</span>
            </summary>
            <div class="settings-disclosure-body">{body.into_any()}</div>
        </details>
    }
    .into_any()
}

pub(super) fn add_item(
    label: &'static str,
    body: impl IntoView,
    id: Option<&'static str>,
    expanded: bool,
) -> AnyView {
    view! {
        <details id=id class="settings-disclosure settings-add" open=expanded>
            <summary>{icon(Icon::Plus)}<span>{label}</span></summary>
            <div class="settings-disclosure-body">{body.into_any()}</div>
        </details>
    }
    .into_any()
}

pub(super) fn color_control(
    name: Option<&'static str>,
    value: String,
    label: &'static str,
    described_by: Option<String>,
) -> impl IntoView + use<> {
    let swatch = format!("--swatch:{value}");
    view! {
        <span class="settings-color-control" style=swatch>
            <span class="settings-color-chip" aria-hidden="true"></span>
            <input type="color" name=name value=value aria-label=label aria-describedby=described_by/>
        </span>
    }
}

fn count(total: usize, singular: &str, plural: &str) -> String {
    format!("{total} {}", if total == 1 { singular } else { plural })
}

fn calendar_summary(sources: &[Source], meals: usize) -> String {
    let google = sources
        .iter()
        .filter(|source| matches!(source.id, SourceId::Google(_)))
        .count();
    let summary = [
        (google, "Google calendar", "Google calendars"),
        (sources.len() - google, "ICS feed", "ICS feeds"),
        (meals, "meal feed", "meal feeds"),
    ]
    .into_iter()
    .filter(|(total, _, _)| *total > 0)
    .map(|(total, singular, plural)| count(total, singular, plural))
    .collect::<Vec<_>>();
    if summary.is_empty() {
        "No sources connected".into()
    } else {
        summary.join(" · ")
    }
}

fn appearance_summary(config: &Config) -> String {
    if config.background == Background::None {
        return "Plain white".into();
    }
    let scenery = match config.season {
        Season::Automatic => "Seasonal scenery",
        Season::Spring => "Spring scenery",
        Season::Summer => "Summer scenery",
        Season::Autumn => "Autumn scenery",
        Season::Winter => "Winter scenery",
    };
    let lighting = match config.lighting {
        Lighting::Automatic => "Automatic lighting",
        Lighting::Day => "Day lighting",
        Lighting::Twilight => "Twilight lighting",
        Lighting::Night => "Night lighting",
    };
    format!("{scenery} · {lighting}")
}

fn school_summary(schools: &[School]) -> String {
    let shown: Vec<_> = schools.iter().filter(|school| school.shown()).collect();
    match shown.as_slice() {
        [] if schools.is_empty() => "No school menus".into(),
        [] => "Off".into(),
        [school] => {
            let meals = match (&school.breakfast, &school.lunch) {
                (Some(_), Some(_)) => "Breakfast and lunch",
                (Some(_), None) => "Breakfast",
                _ => "Lunch",
            };
            if school.name.is_empty() {
                meals.into()
            } else {
                format!("{} · {meals}", school.name)
            }
        }
        _ => count(shown.len(), "active school", "active schools"),
    }
}

fn school_meals(
    config: &meals::Config,
    calendars: &[Source],
    meal_sources: &[Source],
    feedback: Option<Feedback>,
) -> impl IntoView + use<> {
    let sources: Vec<_> = meal_sources.iter().chain(calendars).collect();
    view! {
        {notice(feedback, Section::Meals)}
        <section class="settings-group">
            {(!sources.is_empty()).then(|| view! {
                <div><a class="settings-button" href="/settings?open=school-meals#school-meals">"Refresh status"</a></div>
            })}
            <div class="settings-list">
                {config.schools.iter().enumerate().map(|(index, school)| {
                    let meals = match (&school.breakfast, &school.lunch) {
                        (Some(_), Some(_)) => "Breakfast and lunch",
                        (Some(_), None) => "Breakfast",
                        (None, Some(_)) => "Lunch",
                        _ => "No feeds selected",
                    };
                    let detail = if school.enabled { meals } else { "Hidden from the wall" };
                    disclosure("settings-disclosure", view! {
                        <span class="settings-row-text">
                            <span class="settings-row-title">{school.title(index)}</span>
                            <span class="settings-detail">{detail}</span>
                        </span>
                    }, school_form(Some(school), index, config.schools.len(), &sources))
                }).collect_view()}
            </div>
            {add_item("Add school", school_form(None, config.schools.len(), config.schools.len(), &sources), None, false)}
        </section>
        <section class="settings-group">
            <h3>"Meal feeds"</h3>
            <ul class="settings-calendars" aria-label="Meal feeds">
                {config.sources.iter().enumerate().map(|(index, feed)| {
                    let id = feed.id();
                    let wall_source = calendars.iter().find(|source| source.id == id);
                    let source = meal_sources.iter().find(|source| source.id == id).or(wall_source);
                    let name = source.map(Source::name).map(str::to_owned).unwrap_or_else(|| match feed {
                        meals::Source::Local(file) => file.display().to_string(),
                        meals::Source::Subscription(_) => format!("Meal feed {}", index + 1),
                    });
                    let status = source.map_or("Waiting for status", Source::status);
                    let remove_label = format!("Remove meal feed {name}");
                    let confirm = if wall_source.is_some() {
                        "Remove this meal feed? It will still be available in Calendar sources."
                    } else if config.schools.iter().any(|school| school.uses_source(&id)) {
                        "Remove this meal feed? Removing this feed also clears it from any schools using it."
                    } else {
                        "Remove this meal feed?"
                    };
                    view! {
                        <li>
                            {disclosure("settings-disclosure", view! {
                                <span class="settings-row-text">
                                    <span class="settings-row-title">{name}</span>
                                    <span class="settings-detail">{status}</span>
                                </span>
                            }, view! {
                                {source.and_then(|source| source.snapshot.problem()).map(|problem| view! {
                                    <p class="settings-detail">{problem.to_owned()}</p>
                                })}
                                <form class="settings-actions" method="post" action="/settings/configuration">
                                    <input type="hidden" name="section" value="meals"/>
                                    <input type="hidden" name="meal_source_id" value=source_value(&id)/>
                                    <button type="submit" name="meal_action" value="remove_source"
                                        class="settings-destructive" data-confirm=confirm aria-label=remove_label>{icon(Icon::Trash)}"Remove feed"</button>
                                </form>
                            })}
                        </li>
                    }
                }).collect_view()}
            </ul>
            {add_item("Add meal feed", view! {
                <form class="settings-form" method="post" action="/settings/configuration">
                    <input type="hidden" name="section" value="meals"/>
                    <div class="settings-field">
                        <label for="meal-source">"Subscription URL or filename"</label>
                        <input id="meal-source" name="meal_source" type="text" autocomplete="off" spellcheck="false"
                            aria-describedby="meal-source-help" required/>
                        <small class="settings-detail" id="meal-source-help">
                            "Use an HTTPS or webcal URL, or a filename in the host’s meals directory (" <code>"./meals"</code> " by default)."
                        </small>
                    </div>
                    <div class="settings-actions"><button type="submit" name="meal_action" value="add_source">{icon(Icon::Plus)}"Add feed"</button></div>
                </form>
            }, None, false)}
        </section>
    }
}

fn school_form(
    school: Option<&School>,
    index: usize,
    total: usize,
    sources: &[&Source],
) -> impl IntoView + use<> {
    let name = school.map(|school| school.name.clone()).unwrap_or_default();
    let id = school.map(|school| school.id.clone());
    let enabled = school.is_none_or(|school| school.enabled);
    let breakfast = school.and_then(|school| school.breakfast.as_ref());
    let lunch = school.and_then(|school| school.lunch.as_ref());
    let save_action = if school.is_some() { "save" } else { "add" };
    let save_label = if school.is_some() {
        "Save school"
    } else {
        "Add school"
    };
    view! {
        <form class="settings-form" method="post" action="/settings/configuration">
            <input type="hidden" name="section" value="meals"/>
            {id.map(|id| view! { <input type="hidden" name="school_id" value=id/> })}
            <label class="settings-field">
                "School name"
                <input name="school_name" value=name maxlength="80" required=school.is_none()/>
            </label>
            <div class="school-settings-sources">
                {meal_select("Breakfast", "breakfast_source", breakfast, sources)}
                {meal_select("Lunch", "lunch_source", lunch, sources)}
            </div>
            <label class="settings-checkbox">
                <input type="checkbox" role="switch" name="school_enabled" value="1" checked=enabled/>
                "Show on the wall"
            </label>
            <div class="settings-actions">
                <button type="submit" name="meal_action" value=save_action>{school.is_none().then(|| icon(Icon::Plus))}{save_label}</button>
                {school.is_some().then(|| view! {
                    <button type="submit" name="meal_action" value="move_up" class="settings-secondary" formnovalidate disabled=index == 0>"Move up"</button>
                    <button type="submit" name="meal_action" value="move_down" class="settings-secondary" formnovalidate disabled=index + 1 == total>"Move down"</button>
                    <button type="submit" name="meal_action" value="remove" class="settings-destructive" data-confirm="Remove this school menu from the wall? Its feeds remain available." formnovalidate>{icon(Icon::Trash)}"Remove school"</button>
                })}
            </div>
        </form>
    }
}

fn meal_select(
    title: &'static str,
    field: &'static str,
    selected: Option<&SourceId>,
    sources: &[&Source],
) -> impl IntoView + use<> {
    let source = sources.iter().find(|source| Some(&source.id) == selected);
    let disconnected = selected.filter(|_| source.is_none()).map(source_value);
    view! {
        <div class="settings-field">
            <label class="settings-field">
                {title}
                <select name=field>
                    <option value="" selected=selected.is_none()>"No source"</option>
                    {disconnected.map(|value| view! { <option value=value selected>"Disconnected source"</option> })}
                    {sources.iter().map(|source| view! {
                        <option value=source_value(&source.id) selected=Some(&source.id) == selected>
                            {source.name().to_owned()}
                        </option>
                    }).collect_view()}
                </select>
            </label>
            {source.map(|source| {
                let last_refresh = source.snapshot.synced_at().map(|at| at.with_timezone(&Local));
                let names_link = display_names::Browse::for_source(&source.id).link();
                view! {
                    <p class="settings-detail">
                        {source.status()}
                        {last_refresh.map(|at| view! {
                            " · Last refreshed " <time datetime=at.to_rfc3339()>{at.format("%b %-d, %-I:%M %p").to_string()}</time>
                        })}
                        {source.snapshot.problem().map(|problem| format!(" · {problem}"))}
                    </p>
                    <div><a class="settings-button" href=names_link>{icon(Icon::Pencil)}"Edit menu display names"</a></div>
                }
            })}
        </div>
    }
}

fn source_value(id: &SourceId) -> String {
    serde_json::to_string(id).expect("serializable calendar ID")
}

fn calendars(
    config: &Config,
    sources: &[Source],
    google_calendars: Option<&Result<Vec<Calendar>, String>>,
    feedback: Option<Feedback>,
) -> impl IntoView + use<> {
    view! {
        {notice(feedback, Section::Calendar)}
        {(!sources.is_empty()).then(|| view! {
            <div><a class="settings-button" href="/settings?open=calendars#calendars">"Refresh status"</a></div>
        })}
        {if sources.is_empty() {
            view! { <p>"No calendars connected."</p> }.into_any()
        } else {
            view! {
                <ul class="settings-calendars" aria-label="Calendar sync status">
                    {sources.iter().enumerate().map(|(index, source)| calendar_row(source, index)).collect_view()}
                </ul>
            }.into_any()
        }}
        {ics_connection(feedback)}
        {google_connection(&config.google, google_calendars, feedback)}
    }
}

fn calendar_row(source: &Source, index: usize) -> impl IntoView + use<> {
    let name = source.name().to_owned();
    let source_name = source.source_name().to_owned();
    let calendar = serde_json::to_string(&source.id).expect("serializable calendar ID");
    let identity = match &source.id {
        SourceId::Google(id) if id != &name => Some(id.clone()),
        _ => None,
    };
    let custom_name = source.label.clone().unwrap_or_default();
    let use_custom_color = source.custom_color.is_some();
    let color = source
        .calendar_color()
        .map_or_else(|| DEFAULT_FEED_COLOR.to_owned(), |color| color.accent);
    let swatch = format!("--swatch:{color}");
    let color_help = format!("calendar-color-help-{index}");
    let removes = format!("Remove {name}");
    let last_sync = source
        .snapshot
        .synced_at()
        .map(|at| at.with_timezone(&Local));
    let problem = source.snapshot.problem().map(str::to_owned);
    let issues = match &source.snapshot {
        Snapshot::Loaded { data, .. } => data.issue_summary(),
        _ => None,
    };
    let badge_class = if problem.is_some() {
        "calendar-status calendar-status-problem"
    } else if last_sync.is_some() {
        "calendar-status calendar-status-synced"
    } else {
        "calendar-status"
    };
    view! {
        <li class="settings-calendar">
            {disclosure("settings-disclosure", view! {
                <span class="settings-row-identity">
                    <span class="settings-row-color" style=swatch aria-hidden="true"></span>
                    <span class="settings-row-text">
                        <span class="settings-row-title">{name}</span>
                        <span class="settings-detail">
                            {source.id.kind()}" · "<span class=badge_class>{source.status()}</span>
                        </span>
                    </span>
                </span>
            }, view! {
                <div class="settings-detail calendar-sync-detail">
                    {identity.map(|id| view! { <span>"Calendar ID · "{id}</span> })}
                    {last_sync.map_or_else(
                        || view! { <span>"No successful sync yet"</span> }.into_any(),
                        |last_sync| view! {
                            <span>"Last synced "<time datetime=last_sync.to_rfc3339()>{last_sync.format("%b %-d, %-I:%M %p").to_string()}</time></span>
                        }.into_any()
                    )}
                    {problem.map(|message| view! { <span>{message}</span> })}
                    {issues.map(|message| view! { <span title=message>"Some events could not be read"</span> })}
                </div>
                <form class="calendar-edit-form" method="post" action="/settings/configuration">
                    <input type="hidden" name="section" value="calendar"/>
                    <input type="hidden" name="calendar" value=calendar/>
                    <label class="settings-field">
                        "Display name"
                        <input name="calendar_name" value=custom_name placeholder=source_name maxlength="80"/>
                    </label>
                    <div class="calendar-color-field">
                        <label class="settings-checkbox">
                            <input type="checkbox" role="switch" name="use_custom_color" value="1" checked=use_custom_color/>
                            "Use custom color"
                        </label>
                        {color_control(Some("calendar_color"), color, "Calendar color", Some(color_help.clone()))}
                        <small class="settings-detail" id=color_help>"Apply this color to every event on this calendar."</small>
                    </div>
                    <div class="settings-actions">
                        <button type="submit">"Save calendar"</button>
                        <button type="submit" class="settings-destructive" name="remove_calendar" value="1"
                            data-confirm="Remove this calendar from RustyWall?" formnovalidate aria-label=removes>{icon(Icon::Trash)}"Remove calendar"</button>
                    </div>
                </form>
            })}
        </li>
    }
}

fn ics_connection(feedback: Option<Feedback>) -> impl IntoView + use<> {
    view! {
        {notice(feedback, Section::Ics)}
        {add_item("Add ICS feed", view! {
            <form class="settings-connection-form" method="post" action="/settings/configuration">
                <input type="hidden" name="section" value="ics"/>
                <div class="settings-field">
                    <label for="ics-url">"Subscription URL"</label>
                    <input id="ics-url" name="ics_url" type="password" autocomplete="new-password"
                        spellcheck="false" maxlength="4096" aria-describedby="ics-url-help" required/>
                    <small id="ics-url-help" class="settings-detail">"Use an HTTPS or webcal subscription URL."</small>
                </div>
                <div class="settings-field">
                    <label for="ics-label">"Feed name (optional)"</label>
                    <input id="ics-label" name="ics_label" type="text" maxlength="80"/>
                </div>
                <div><button type="submit">{icon(Icon::Plus)}"Add feed"</button></div>
            </form>
        }, None, false)}
    }
}

fn google_connection(
    config: &crate::settings::Google,
    calendars: Option<&Result<Vec<Calendar>, String>>,
    feedback: Option<Feedback>,
) -> impl IntoView + use<> {
    let signed_in = config.oauth.is_some();
    let manual = config.token.is_some();
    view! {
        <section class="settings-group" data-separated aria-labelledby="google-heading">
            <h3 id="google-heading">"Google Calendar"</h3>
            {notice(feedback, Section::Google)}
            {signed_in.then(|| view! {
                <p class="settings-status">"Google signed in · automatic token renewal"</p>
            })}
            {(signed_in || manual).then(|| view! {
                <div><a class="settings-button" href="/settings?google_calendars=true#google-calendars">
                    {icon(Icon::Plus)}"Add Google calendars"
                </a></div>
            })}
            {calendars.map(|calendars| google_calendar_list(&config.ids, calendars))}
            {disclosure("settings-disclosure settings-advanced", if signed_in || manual { "Google connection" } else { "Connect Google" }, view! {
                <form class="settings-connection-form" method="post" action="/settings/google/connect">
                    <p class="settings-detail">
                        "Create a Desktop app OAuth client in your Google Cloud project with the Calendar API enabled. "
                        "Start sign-in from "<a href="http://127.0.0.1:3030/settings?open=calendars#google-heading">"127.0.0.1:3030/settings"</a>
                        " in a browser on the RustyWall host."
                    </p>
                    <p class="settings-detail">
                        "Use "<a href="https://support.google.com/cloud/answer/15549945?hl=en#zippy=%2Cpersonal">"Personal mode"</a>
                        " for a new project authorized by one account. For an External project, publish it to avoid weekly sign-ins."
                    </p>
                    <div class="settings-field">
                        <label for="google-client-id">"Client ID"</label>
                        <input id="google-client-id" name="client_id" type="text"
                            maxlength="256" spellcheck="false" required=!signed_in/>
                    </div>
                    <div class="settings-field">
                        <label for="google-client-secret">"Client secret"</label>
                        <input id="google-client-secret" name="client_secret" type="password"
                            autocomplete="new-password" maxlength="512" spellcheck="false" required=!signed_in/>
                    </div>
                    {signed_in.then(|| view! {
                        <p class="settings-detail">"Leave both fields blank to reuse this connection’s OAuth client."</p>
                    })}
                    <div><button type="submit">"Sign in with Google"</button></div>
                </form>
                {(signed_in || manual).then(|| view! {
                    <form method="post" action="/settings/configuration">
                        <input type="hidden" name="section" value="google"/>
                        <button type="submit" name="disconnect_google" value="1" class="settings-destructive"
                            data-confirm="Disconnect Google Calendar and remove its saved credentials from RustyWall?">
                            {icon(Icon::Trash)}"Disconnect Google"
                        </button>
                    </form>
                })}
            })}
            {disclosure("settings-disclosure settings-advanced", "Manual Google settings", view! {
                <form class="settings-connection-form" method="post" action="/settings/configuration">
                    <input type="hidden" name="section" value="google"/>
                    <div class="settings-field">
                        <label for="google-ids">"Add calendar IDs"</label>
                        <input id="google-ids" name="google_ids" type="text"
                            maxlength="4096" spellcheck="false" aria-describedby="google-ids-help"/>
                        <small id="google-ids-help" class="settings-detail">"Separate multiple IDs with commas."</small>
                    </div>
                    <div class="settings-field">
                        <label for="google-token">"OAuth access token"</label>
                        <input id="google-token" name="google_token" type="password" autocomplete="new-password"
                            spellcheck="false" maxlength="4096" aria-describedby="google-token-help"/>
                        <small id="google-token-help" class="settings-detail">
                            {if signed_in { "Entering a manual token replaces automatic Google sign-in." }
                             else if manual { "An access token is configured. Leave this field blank to keep it." }
                             else { "Use an access token with the Google Calendar read-only scope." }}
                        </small>
                    </div>
                    <div><button type="submit">"Save Google connection"</button></div>
                </form>
            })}
        </section>
    }
}

fn google_calendar_list(
    ids: &[String],
    result: &Result<Vec<Calendar>, String>,
) -> impl IntoView + use<> {
    let entries = match result {
        Ok(calendars) if calendars.is_empty() => view! { <p>"No readable Google calendars were returned."</p> }.into_any(),
        Ok(calendars) => view! {
            <ul class="settings-events">
                {calendars.iter().map(|calendar| {
                    let id = calendar.id.clone();
                    let name = calendar.summary.clone();
                    let configured = ids.contains(&id);
                    let button_label = format!("Add {name}");
                    view! {
                        <li class="settings-event">
                            <span>{name}</span>
                            {if configured {
                                view! { <span class="settings-detail">"Added"</span> }.into_any()
                            } else {
                                view! {
                                    <form method="post" action="/settings/configuration">
                                        <input type="hidden" name="section" value="google"/>
                                        <input type="hidden" name="google_picker" value="1"/>
                                        <button type="submit" name="google_ids" value=id aria-label=button_label>{icon(Icon::Plus)}"Add"</button>
                                    </form>
                                }.into_any()
                            }}
                        </li>
                    }
                }).collect_view()}
            </ul>
        }.into_any(),
        Err(message) => {
            let message = format!("Could not list Google calendars. {message}");
            view! { <p class="settings-status" role="alert">{message}</p> }.into_any()
        }
    };
    view! {
        <section id="google-calendars" aria-label="Available Google calendars">
            <h4>"Available Google calendars"</h4>
            {entries}
        </section>
    }
}

fn display(
    config: &Config,
    sources: &[Source],
    zone: String,
    now: DateTime<Local>,
    feedback: Option<Feedback>,
) -> impl IntoView + use<> {
    let seasonal = config.background == Background::Seasonal;
    let season = config.season;
    let lighting = config.lighting;
    let accent = config.calendar_accent.as_ref();
    let accent_color = accent.map_or("#e68049", |color| color.as_str()).to_owned();
    view! {
        {notice(feedback, Section::Display)}
        <form class="settings-form" method="post" action="/settings/configuration">
            <input type="hidden" name="section" value="display"/>
            <section class="settings-group" aria-labelledby="background-heading">
                <h3 id="background-heading">"Background and lighting"</h3>
                <div class="settings-field">
                <label for="background">"Background"</label>
                <select id="background" name="background">
                    <option value="seasonal" selected=seasonal>"Seasonal scenery"</option>
                    <option value="none" selected=!seasonal>"Plain white"</option>
                </select>
            </div>
            <div class="seasonal-display-options">
                <div class="settings-field">
                    <label for="season">"Season"</label>
                    <select id="season" name="season">
                        <option value="automatic" selected=season == Season::Automatic>"Automatic"</option>
                        <option value="spring" selected=season == Season::Spring>"Spring"</option>
                        <option value="summer" selected=season == Season::Summer>"Summer"</option>
                        <option value="autumn" selected=season == Season::Autumn>"Autumn"</option>
                        <option value="winter" selected=season == Season::Winter>"Winter"</option>
                    </select>
                </div>
                <div class="settings-field">
                    <label for="lighting">"Lighting"</label>
                    <select id="lighting" name="lighting">
                        <option value="automatic" selected=lighting == Lighting::Automatic>"Automatic"</option>
                        <option value="day" selected=lighting == Lighting::Day>"Day"</option>
                        <option value="twilight" selected=lighting == Lighting::Twilight>"Twilight"</option>
                        <option value="night" selected=lighting == Lighting::Night>"Night"</option>
                    </select>
                </div>
            </div>
            </section>
            <section class="settings-group" aria-labelledby="accent-heading">
                <h3 id="accent-heading">"Calendar accent"</h3>
                <div class="calendar-color-field">
                <label class="settings-checkbox">
                    <input type="checkbox" role="switch" name="use_custom_calendar_accent" value="1" checked=accent.is_some()/>
                    "Use custom accent"
                </label>
                {color_control(Some("calendar_accent"), accent_color, "Calendar accent color", None)}
            </div>
            </section>
            <section class="settings-group settings-legend" aria-labelledby="legend-heading">
                <h3 id="legend-heading">"Calendar legend"</h3>
                <label class="settings-checkbox">
                    <input type="checkbox" role="switch" id="show-calendar-legend" name="show_calendar_legend" value="1"
                        checked=config.show_calendar_legend aria-describedby="calendar-legend-help"/>
                    "Show calendar color legend"
                </label>
                <div id="legend-options" class="settings-group">
                    <div class="settings-field">
                        <label for="legend-mode">"Legend entries"</label>
                        <select id="legend-mode" name="legend_mode" aria-describedby="calendar-legend-help">
                            <option value="calendar" selected=config.legend_mode == LegendMode::Calendar>"Calendar colors"</option>
                            <option value="custom" selected=config.legend_mode == LegendMode::Custom>"Custom entries"</option>
                        </select>
                        <small id="calendar-legend-help" class="settings-detail">
                            "Use calendar names and colors or label event colors yourself."
                        </small>
                    </div>
                    {legend_editor(&config.legend_entries, sources, config.legend_mode == LegendMode::Custom)}
                </div>
            </section>
            <label class="settings-checkbox">
                <input type="checkbox" role="switch" name="show_wall_version" value="1" checked=config.show_wall_version/>
                "Show version on wall display"
            </label>
            <p class="settings-detail">"Display time zone · "{zone}</p>
            <div class="settings-actions"><button type="submit">"Save appearance"</button></div>
        </form>
        {typography(config.typography, now, feedback).into_any()}
    }
}

fn legend_editor(
    entries: &[LegendEntry],
    sources: &[Source],
    custom: bool,
) -> impl IntoView + use<> {
    let mut colors = BTreeSet::new();
    for source in sources {
        if let Some(color) = source.calendar_color() {
            colors.insert(color.accent);
        }
        if source.custom_color.is_none()
            && let Some(calendar) = source.data()
        {
            colors.extend(
                calendar
                    .events
                    .values()
                    .flatten()
                    .filter_map(|event| event.color.as_ref())
                    .map(|color| color.accent.clone()),
            );
        }
    }
    colors.insert(DEFAULT_FEED_COLOR.to_owned());
    view! {
        <fieldset id="legend-editor" class="legend-editor settings-group" aria-label="Custom legend entries" disabled=!custom hidden=!custom>
            <div class="legend-editor-rows">
                {entries.iter().map(|entry| legend_row(entry.label.clone(), entry.color.as_str().to_owned(), &colors, false))
                    .collect_view()}
            </div>
            <div class="settings-actions">
                <button type="button" data-add-legend>{icon(Icon::Plus)}"Add legend entry"</button>
                <span class="settings-detail" data-legend-note hidden>"Save appearance to apply your legend changes."</span>
            </div>
            <template>{legend_row(String::new(), DEFAULT_FEED_COLOR.to_owned(), &colors, true)}</template>
        </fieldset>
        <script inner_html=include_str!("legend-editor.js")></script>
    }
}

fn legend_row(
    label: String,
    color: String,
    event_colors: &BTreeSet<String>,
    draft: bool,
) -> impl IntoView + use<> {
    let swatch = format!("--swatch:{color}");
    let summary = label.clone();
    view! {
        {disclosure("settings-disclosure legend-editor-row", view! {
            <span class="settings-row-identity">
                <span class="settings-row-color" style=swatch aria-hidden="true" data-legend-swatch></span>
                <span class="settings-row-title" data-legend-label>{summary}</span>
            </span>
        }, view! {
            <div class="settings-field-grid">
                <label class="settings-field">
                    "Label"
                    <input type="text" value=label required maxlength="80" pattern=r".*\S.*"/>
                </label>
                <label class="settings-field">
                    "Color"
                    {color_control(None, color, "Legend color", None)}
                </label>
            </div>
            {disclosure("settings-disclosure settings-advanced legend-event-colors", "Event colors", view! {
                <div class="legend-swatches">
                    {event_colors.iter().map(|color| {
                        let style = format!("--legend-swatch:{color}");
                        view! { <button type="button" class="legend-swatch" data-event-color=color.clone()
                            style=style aria-label=format!("Use {color}") title=color.clone()></button> }
                    }).collect_view()}
                </div>
            })}
            <div class="settings-actions">
                {draft.then(|| view! {
                    <button type="button" data-stage-legend class="settings-primary">{icon(Icon::Plus)}"Add entry"</button>
                    <button type="button" data-cancel-legend>"Cancel"</button>
                })}
                <button type="button" class="settings-destructive" data-remove-legend hidden=draft>
                    {icon(Icon::Trash)}"Remove legend entry"
                </button>
            </div>
        })}
    }
}

fn typography(
    config: Typography,
    now: DateTime<Local>,
    feedback: Option<Feedback>,
) -> impl IntoView + use<> {
    let controls = [
        (
            "Header",
            "font_header",
            "--header-font-scale",
            config.header,
        ),
        (
            "Calendar grid",
            "font_calendar",
            "--calendar-font-scale",
            config.calendar,
        ),
        (
            "Sidebar",
            "font_sidebar",
            "--sidebar-font-scale",
            config.sidebar,
        ),
        (
            "School menus",
            "font_school_menus",
            "--school-menus-font-scale",
            config.school_menus,
        ),
    ];
    view! {
        <form id="typography" class="settings-form" data-separated method="post" action="/settings/configuration"
            aria-labelledby="typography-heading" data-default-scale=FontScale::DEFAULT.to_string()>
            <input type="hidden" name="section" value="typography"/>
            <h3 id="typography-heading">"Typography"</h3>
            {notice(feedback, Section::Typography)}
            <div class="typography-controls">
                {controls.into_iter().map(|(label, field, property, scale)| {
                    let percent = u8::from(scale);
                    view! {
                        <div class="settings-field typography-control">
                            <label for=field>{label}</label>
                            <div class="typography-slider">
                                <input id=field name=field type="range" value=percent.to_string()
                                    min=FontScale::MIN.to_string() max=FontScale::MAX.to_string()
                                    step=FontScale::STEP.to_string() data-scale-property=property
                                    aria-valuetext=format!("{percent}%")/>
                                <output for=field>{format!("{percent}%")}</output>
                                <button type="button" data-reset-scale aria-label=format!("Reset {label} font scale")>"Reset"</button>
                            </div>
                        </div>
                    }
                }).collect_view()}
            </div>
            {super::typography_preview(config, now).into_any()}
            <div class="settings-actions">
                <button type="submit">"Save typography"</button>
                <button type="button" data-reset-all>"Reset all"</button>
            </div>
        </form>
        <script inner_html=include_str!("typography-preview.js")></script>
    }
}

fn calendar_layout(config: &Config, feedback: Option<Feedback>) -> impl IntoView + use<> {
    let display_mode = config.display_mode;
    let wrap_event_titles = config.wrap_event_titles;
    view! {
        {notice(feedback, Section::CalendarLayout)}
        <form class="settings-form" method="post" action="/settings/configuration">
            <input type="hidden" name="section" value="calendar_layout"/>
            <fieldset class="settings-field" aria-describedby="display-mode-help">
                <legend>"Display mode"</legend>
                <div class="settings-segment">
                    <label><input type="radio" name="display_mode" value=DisplayMode::Calendar.key()
                        checked=display_mode == DisplayMode::Calendar/>{icon(Icon::Calendar)}"Calendar"</label>
                    <label><input type="radio" name="display_mode" value=DisplayMode::Agenda.key()
                        checked=display_mode == DisplayMode::Agenda/>{icon(Icon::Agenda)}"Agenda"</label>
                </div>
                <small id="display-mode-help" class="settings-detail">"Press A on the wall display to switch views."</small>
            </fieldset>
            <label class="settings-checkbox">
                <input type="checkbox" role="switch" name="wrap_event_titles" value="1"
                    checked=wrap_event_titles aria-describedby="wrap-event-titles-help"/>
                "Wrap event titles"
            </label>
            <p id="wrap-event-titles-help" class="settings-detail">"Allow event titles to occupy up to two lines in Calendar view."</p>
            <div><button type="submit">"Save calendar layout"</button></div>
        </form>
    }
}

fn sidebar_modules_summary(
    modules: SidebarModules,
    order: SidebarOrder,
    chores_available: bool,
    goals_available: bool,
) -> String {
    let today = modules.today.then_some("Today");
    let upcoming = modules.upcoming.then_some("Upcoming");
    let chores = (modules.chores && chores_available).then_some("Chores");
    let goals = (modules.rewards && goals_available).then_some("Reward goals");
    let modules = match order {
        SidebarOrder::TodayFirst => [today, upcoming, chores, goals],
        SidebarOrder::UpcomingFirst => [upcoming, today, chores, goals],
    };
    let names: Vec<_> = modules.into_iter().flatten().collect();
    if names.is_empty() {
        "Off".into()
    } else {
        names.join(", ")
    }
}

fn sidebar(
    config: Sidebar,
    chores_available: bool,
    rewards_enabled: bool,
    feedback: Option<Feedback>,
) -> impl IntoView + use<> {
    let calendar = config.calendar;
    let agenda = config.agenda;
    let rows = [
        (
            "Today",
            "sidebar_today",
            calendar.today,
            "sidebar_agenda_today",
            agenda.today,
        ),
        (
            "Upcoming",
            "sidebar_upcoming",
            calendar.upcoming,
            "sidebar_agenda_upcoming",
            agenda.upcoming,
        ),
        (
            "Chores",
            "sidebar_calendar_chores",
            calendar.chores,
            "sidebar_agenda_chores",
            agenda.chores,
        ),
    ];
    let show_chore_note = (calendar.chores || agenda.chores) && !chores_available;
    let options_open =
        feedback.is_some_and(|feedback| feedback.section == Section::Sidebar && feedback.error);
    view! {
        {notice(feedback, Section::Sidebar)}
        <form class="settings-form sidebar-settings" method="post" action="/settings/configuration">
            <input type="hidden" name="section" value="sidebar"/>
            <p class="settings-detail">"Choose which modules appear in each view."</p>
            <table class="sidebar-matrix" aria-label="Sidebar modules by view">
                <thead>
                    <tr><th scope="col">"Module"</th><th scope="col">"Calendar"</th><th scope="col">"Agenda"</th></tr>
                </thead>
                <tbody>
                    {rows.into_iter().map(|(module, calendar_name, calendar_on, agenda_name, agenda_on)| view! {
                        <tr>
                            <th scope="row">{module}</th>
                            {sidebar_cell(calendar_name, calendar_on, format!("{module} in Calendar"))}
                            {sidebar_cell(agenda_name, agenda_on, format!("{module} in Agenda"))}
                        </tr>
                    }).collect_view()}
                    {rewards_enabled.then(|| view! {
                        <tr>
                            <th scope="row">"Reward goals"</th>
                            {sidebar_cell("sidebar_calendar_rewards", calendar.rewards, "Reward goals in Calendar".into())}
                            {sidebar_cell("sidebar_agenda_rewards", agenda.rewards, "Reward goals in Agenda".into())}
                        </tr>
                    })}
                </tbody>
            </table>
            {(!rewards_enabled && calendar.rewards).then(|| view! {
                <input type="hidden" name="sidebar_calendar_rewards" value="1"/>
            })}
            {(!rewards_enabled && agenda.rewards).then(|| view! {
                <input type="hidden" name="sidebar_agenda_rewards" value="1"/>
            })}
            {show_chore_note.then(|| view! {
                <p class="settings-detail">"The Chores module appears when chores are enabled and the household has a member."</p>
            })}
            <p class="settings-detail">"The sidebar hides automatically when the current view has no modules to show."</p>
            <details class="settings-disclosure settings-advanced sidebar-shared" open=options_open>
                <summary>"Shared sidebar options"<span class="settings-chevron">{icon(Icon::Chevron)}</span></summary>
                <div class="settings-disclosure-body">
                <div class="sidebar-settings-fields">
                    <label class="settings-field">
                        "Module order"
                        <select name="sidebar_order">
                            <option value="today_first" selected=config.order == SidebarOrder::TodayFirst>"Today first"</option>
                            <option value="upcoming_first" selected=config.order == SidebarOrder::UpcomingFirst>"Upcoming first"</option>
                        </select>
                    </label>
                    <label class="settings-field">
                        "Upcoming days"
                        <input type="number" name="sidebar_lookahead" value=config.lookahead.to_string()
                            min="1" max=SIDEBAR_MAX_LOOKAHEAD.to_string() required/>
                    </label>
                </div>
                <label class="settings-checkbox sidebar-elapsed">
                    <input type="checkbox" role="switch" name="sidebar_show_elapsed" value="1" checked=config.show_elapsed/>
                    "Keep elapsed events visible in Today"
                </label>
                </div>
            </details>
            <div><button type="submit">"Save sidebar"</button></div>
        </form>
    }
}

fn sidebar_cell(name: &'static str, checked: bool, label: String) -> impl IntoView {
    view! {
        <td><label><input type="checkbox" name=name value="1" checked=checked aria-label=label/></label></td>
    }
}

fn weather(
    config: &Weather,
    forecast: &WeatherSnapshot,
    feedback: Option<Feedback>,
) -> impl IntoView + use<> {
    let location = config
        .postal_location
        .as_ref()
        .map(|location| location.postal.code.clone())
        .or_else(|| {
            config
                .location
                .map(|location| format!("{}, {}", location.latitude, location.longitude))
        })
        .unwrap_or_default();
    let country = config
        .postal_location
        .as_ref()
        .map_or_else(|| "US".into(), |location| location.postal.country.clone());
    let resolved_place = config
        .postal_location
        .as_ref()
        .map(|location| location.name.clone());
    let user_agent = config.user_agent.clone().unwrap_or_default();
    let status = match (config.mode, forecast) {
        (WeatherMode::Forecast, WeatherSnapshot::Ready { stale: true, .. }) => {
            Some("Using the last forecast")
        }
        (WeatherMode::Forecast, WeatherSnapshot::Ready { .. }) => Some("Forecast available"),
        (WeatherMode::Forecast, WeatherSnapshot::Failed(reason)) => Some(*reason),
        (WeatherMode::Forecast, _) => Some("Waiting for a forecast"),
        _ => None,
    };
    let off = config.mode == WeatherMode::Off;
    let live = config.mode == WeatherMode::Forecast;
    let sample = config.mode == WeatherMode::Fixture;
    let nws = config.provider == WeatherProvider::Nws;
    let open_meteo = config.provider == WeatherProvider::OpenMeteo;
    let fahrenheit = config.temperature_unit == TemperatureUnit::Fahrenheit;
    let celsius = config.temperature_unit == TemperatureUnit::Celsius;
    view! {
        {notice(feedback, Section::Weather)}
        <form class="settings-form" method="post" action="/settings/configuration">
            <input type="hidden" name="section" value="weather"/>
            <div class="settings-field">
                <label for="weather-mode">"Weather on the wall"</label>
                <select id="weather-mode" name="weather_mode">
                    <option value="off" selected=off>"Off"</option>
                    <option value="forecast" selected=live>"Live forecast"</option>
                    <option value="fixture" selected=sample>"Sample forecast"</option>
                </select>
            </div>
            <div class="settings-group weather-live-options">
            <div class="settings-field">
                <label for="weather-provider">"Forecast provider"</label>
                <select id="weather-provider" name="weather_provider">
                    <option value="nws" selected=nws>"National Weather Service (US)"</option>
                    <option value="open_meteo" selected=open_meteo>"Open-Meteo (worldwide)"</option>
                </select>
                {open_meteo.then(|| view! {
                    <small class="settings-detail">
                        "Weather data by "<a href="https://open-meteo.com/">"Open-Meteo"</a>
                        " ("<a href="https://creativecommons.org/licenses/by/4.0/">"CC BY 4.0"</a>")."
                    </small>
                })}
            </div>
            <div class="settings-weather-location">
                <div class="settings-field">
                    <label for="weather-location">"Postal code or latitude, longitude"</label>
                    <input id="weather-location" name="location" value=location
                        placeholder="10001 or 40.71, -74.01" maxlength="80" aria-describedby="weather-location-help"/>
                    <small id="weather-location-help" class="settings-detail">
                        "Postal codes are looked up with "<a href="https://www.geonames.org/">"GeoNames"</a>" via "
                        <a href="https://open-meteo.com/en/docs/geocoding-api">"Open-Meteo"</a>"."
                    </small>
                </div>
                <div class="settings-field">
                    <label for="weather-country">"Postal-code country"</label>
                    <input id="weather-country" name="postal_country" value=country list="weather-countries"
                        maxlength="2" spellcheck="false" aria-describedby="weather-country-help"/>
                    <datalist id="weather-countries">
                        <option value="US" label="United States"></option>
                        <option value="CA" label="Canada"></option>
                        <option value="GB" label="United Kingdom"></option>
                        <option value="AU" label="Australia"></option>
                        <option value="DE" label="Germany"></option>
                        <option value="FR" label="France"></option>
                        <option value="IN" label="India"></option>
                        <option value="JP" label="Japan"></option>
                        <option value="NZ" label="New Zealand"></option>
                    </datalist>
                    <small id="weather-country-help" class="settings-detail">"Use a two-letter country code with a postal code."</small>
                </div>
            </div>
            {resolved_place.map(|place| view! { <p class="settings-status">"Matched location · "{place}</p> })}
            {disclosure("settings-disclosure settings-advanced weather-nws-options", "NWS options", view! {
                <div class="settings-field">
                    <label for="weather-user-agent">"NWS user agent"</label>
                    <input id="weather-user-agent" name="user_agent" value=user_agent maxlength="300"
                        aria-describedby="weather-user-agent-help"/>
                    <small id="weather-user-agent-help" class="settings-detail">"Leave blank to use RustyWall’s default."</small>
                </div>
            })}
            {status.map(|text| view! { <p class="settings-status">{text}</p> })}
            </div>
            <div class="settings-field">
                <label for="weather-temperature">"Temperature"</label>
                <select id="weather-temperature" name="temperature_unit">
                    <option value="fahrenheit" selected=fahrenheit>"Fahrenheit (°F)"</option>
                    <option value="celsius" selected=celsius>"Celsius (°C)"</option>
                </select>
            </div>
            <div><button type="submit">"Save weather"</button></div>
        </form>
    }
}

pub(super) fn notice(
    feedback: Option<Feedback>,
    section: Section,
) -> Option<impl IntoView + use<>> {
    let feedback = feedback.filter(|item| item.section == section)?;
    let class = if feedback.error {
        "settings-message settings-error"
    } else {
        "settings-toast"
    };
    let role = if feedback.error { "alert" } else { "status" };
    Some(view! { <p class=class role=role>{feedback.message}</p> })
}
