pub(crate) mod chores;
mod countdowns;
pub mod display_names;
mod icons;
mod meals;
pub mod remote;
pub(crate) mod rewards;
pub mod settings;
mod sidebar;
pub mod tablet;
mod weather;
mod weekly_agenda;

use std::{cmp::Reverse, collections::BTreeMap};

use chrono::{DateTime, Datelike, Local, NaiveDate, Timelike};
use leptos::prelude::*;

use crate::{
    appearance::{DisplayMode, FontScale, Settings as AppearanceSettings, Typography},
    calendar::{
        Category, DAYS_PER_WEEK, Event, EventColor, Week, rolling_weeks, sample_events, sort_events,
    },
    countdown::{self, DisplayCountdown, Selections},
    display_names::Mappings,
    feed::{Snapshot, Source, SourceId},
    meals::Menus,
    settings::{LegendEntry as LegendPreference, Sidebar, TemperatureUnit},
    weather::Snapshot as WeatherSnapshot,
};

const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const WEEKDAY_HEADER: f32 = 2.5;
const DAY_HEADER: f32 = 2.5;
const DAY_BOTTOM: f32 = 0.625;
const EVENT_SLOT: f32 = 2.0;
const EVENT_LEADING: f32 = 1.425;
const EVENT_ROW_GAP: f32 = 0.24;
const MIN_EVENT_SLOTS: usize = 2;
pub const DISPLAY_SCRIPT: &str = concat!(
    "(() => {\n",
    include_str!("app/observe-layout.js"),
    "\n",
    include_str!("app/event-title-wrap.js"),
    "\n",
    include_str!("app/sidebar-fit.js"),
    "\n",
    include_str!("app/school-menu-fit.js"),
    "\n",
    include_str!("app/weekly-agenda-fit.js"),
    "\n",
    include_str!("app/display-refresh.js"),
    "\n})();",
);

fn favicons(settings: bool) -> impl IntoView {
    let (name, svg, touch, manifest) = if settings {
        (
            "RustyWall Settings",
            "/brand/settings.svg",
            "/brand/settings-192.png",
            "/brand/settings.webmanifest",
        )
    } else {
        (
            "RustyWall",
            "/brand/favicon.svg",
            "/brand/calendar-192.png",
            "/brand/calendar.webmanifest",
        )
    };
    view! {
        {(!settings).then(|| view! { <link rel="icon" href="/favicon.ico" sizes="16x16 32x32 48x48"/> })}
        <link rel="icon" type="image/svg+xml" href=svg/>
        <link rel="apple-touch-icon" href=touch sizes="192x192"/>
        <meta name="apple-mobile-web-app-title" content=name/>
        <link rel="manifest" href=manifest/>
    }
}

pub type DayColors = BTreeMap<NaiveDate, BTreeMap<usize, EventColor>>;

struct CalendarHeader {
    refresh: Option<u32>,
    source_label: Option<&'static str>,
    issues: Option<String>,
    legend: Vec<LegendEntry>,
}

struct LegendEntry {
    name: String,
    category: Category,
    accent: Option<String>,
}

pub struct DisplayData<'a> {
    pub sources: &'a [Source],
    pub forecast: (&'a WeatherSnapshot, TemperatureUnit),
    pub appearance: AppearanceSettings,
    pub sidebar: Sidebar,
    pub wrap_event_titles: bool,
    pub selections: &'a Selections,
    pub colors: Option<&'a DayColors>,
    pub meals: &'a Menus<'a>,
    pub names: &'a Mappings,
    pub custom_legend: Option<&'a [LegendPreference]>,
    pub household: &'a crate::chores::Household,
}

pub fn page(
    data: DisplayData<'_>,
    now: DateTime<Local>,
    anchor: NaiveDate,
) -> impl IntoView + use<> {
    let DisplayData {
        sources,
        forecast,
        appearance,
        sidebar,
        wrap_event_titles,
        selections,
        colors,
        meals,
        names,
        custom_legend,
        household,
    } = data;
    let today = now.date_naive();
    let modules = sidebar.modules(appearance.display_mode);
    let chores = (household.available() && modules.chores)
        .then(|| household.view(today))
        .flatten();
    let goals = modules.rewards.then(|| household.reward_goals()).flatten();
    let household_sidebar = (chores.is_some() || goals.is_some()).then(|| HouseholdSidebar {
        version: household.tag(today),
        chores,
        goals,
    });
    page_at_period(
        sources,
        forecast,
        now,
        anchor,
        colors,
        appearance,
        sidebar,
        wrap_event_titles,
        selections,
        meals,
        names,
        custom_legend,
        household_sidebar.as_ref(),
    )
}

#[cfg(test)]
fn page_at(
    snapshot: Option<&Snapshot>,
    forecast: &WeatherSnapshot,
    now: DateTime<Local>,
) -> impl IntoView + use<> {
    page_at_with_colors(
        &fixture_sources(snapshot),
        (forecast, TemperatureUnit::Fahrenheit),
        now,
        None,
        AppearanceSettings::default(),
        Sidebar::default(),
        false,
        &Selections::new(),
        &Menus::default(),
        &Mappings::default(),
        None,
    )
}

#[cfg(test)]
fn fixture_sources(snapshot: Option<&Snapshot>) -> Vec<Source> {
    snapshot
        .into_iter()
        .map(|snapshot| Source {
            id: crate::feed::SourceId::Ics("fixture".into()),
            label: None,
            fallback_name: None,
            custom_color: None,
            snapshot: snapshot.clone(),
        })
        .collect()
}

#[cfg(test)]
fn page_at_with_colors(
    sources: &[Source],
    forecast: (&WeatherSnapshot, TemperatureUnit),
    now: DateTime<Local>,
    colors: Option<&DayColors>,
    appearance: AppearanceSettings,
    sidebar: Sidebar,
    wrap_event_titles: bool,
    selections: &Selections,
    meals: &Menus<'_>,
    rules: &Mappings,
    custom_legend: Option<&[LegendPreference]>,
) -> impl IntoView + use<> {
    page_at_period(
        sources,
        forecast,
        now,
        now.date_naive(),
        colors,
        appearance,
        sidebar,
        wrap_event_titles,
        selections,
        meals,
        rules,
        custom_legend,
        None,
    )
}

struct HouseholdSidebar {
    version: String,
    chores: Option<crate::chores::View>,
    goals: Option<crate::rewards::Goals>,
}

fn page_at_period(
    sources: &[Source],
    forecast: (&WeatherSnapshot, TemperatureUnit),
    now: DateTime<Local>,
    anchor: NaiveDate,
    colors: Option<&DayColors>,
    appearance: AppearanceSettings,
    sidebar: Sidebar,
    wrap_event_titles: bool,
    selections: &Selections,
    meals: &Menus<'_>,
    rules: &Mappings,
    custom_legend: Option<&[LegendPreference]>,
    household: Option<&HouseholdSidebar>,
) -> impl IntoView + use<> {
    let events_on = display_events(sources, colors, rules, appearance.display_mode);
    let weeks = rolling_weeks(anchor, &events_on);
    let sidebar_weeks = (sidebar
        .modules(appearance.display_mode)
        .has_calendar_modules()
        && anchor != now.date_naive())
    .then(|| rolling_weeks(now.date_naive(), events_on));
    let header = calendar_header(
        sources,
        meals,
        now,
        appearance.show_calendar_legend,
        custom_legend,
    );
    let countdowns = countdown::for_display(selections, sources, &now);
    display_page(
        weeks,
        household,
        sidebar_weeks.as_ref(),
        anchor,
        forecast,
        now,
        header,
        appearance,
        sidebar,
        wrap_event_titles,
        &countdowns,
        meals,
        rules,
    )
}

fn calendar_header(
    sources: &[Source],
    meals: &Menus<'_>,
    now: DateTime<Local>,
    show_legend: bool,
    custom_legend: Option<&[LegendPreference]>,
) -> CalendarHeader {
    let seconds_to_next_minute = 60 - now.second();
    let loading = sources
        .iter()
        .any(|source| matches!(source.snapshot, Snapshot::Loading));
    let meals_loading = meals
        .schools
        .iter()
        .filter(|school| school.shown())
        .flat_map(|school| [school.breakfast.as_ref(), school.lunch.as_ref()])
        .filter_map(|source| meals.source(source))
        .any(|source| matches!(source.snapshot, Snapshot::Loading));
    let refresh = if loading || meals_loading {
        seconds_to_next_minute.min(5)
    } else {
        seconds_to_next_minute
    };
    let issues = sources
        .iter()
        .filter_map(|source| {
            let Snapshot::Loaded { data, .. } = &source.snapshot else {
                return None;
            };
            data.issue_summary()
        })
        .collect::<Vec<_>>()
        .join(" · ");
    let samples = sources.is_empty();
    let source_label = if samples {
        Some("Sample events")
    } else if sources
        .iter()
        .any(|source| matches!(source.snapshot, Snapshot::Unavailable(_)))
    {
        Some(if sources.len() > 1 {
            "Some calendars are unavailable"
        } else {
            "Calendar unavailable"
        })
    } else if sources.iter().any(|source| {
        matches!(
            source.snapshot,
            Snapshot::Loaded {
                problem: Some(_),
                ..
            }
        )
    }) {
        Some(if sources.len() > 1 {
            "Some calendars are offline"
        } else {
            "Calendar offline · showing last update"
        })
    } else if loading {
        Some("Loading calendar…")
    } else if !issues.is_empty() {
        Some("Some calendar events could not be read")
    } else {
        None
    };
    CalendarHeader {
        refresh: Some(refresh),
        source_label,
        issues: (!issues.is_empty()).then_some(issues),
        legend: if show_legend {
            legend_entries(sources, custom_legend)
        } else {
            Vec::new()
        },
    }
}

fn display_events<'a>(
    sources: &'a [Source],
    colors: Option<&'a DayColors>,
    rules: &'a Mappings,
    mode: DisplayMode,
) -> impl Fn(NaiveDate) -> Vec<Event> + 'a {
    move |date| {
        if sources.is_empty() {
            return sample_events(date);
        }
        let mut events: Vec<_> = sources
            .iter()
            .enumerate()
            .filter_map(|(index, source)| {
                let Snapshot::Loaded { data, .. } = &source.snapshot else {
                    return None;
                };
                let mut events = data.events.get(&date)?.clone();
                if index == 0
                    && let Some(colors) = colors
                {
                    apply_colors(&mut events, date, colors);
                }
                if let Some(default) = source.calendar_color() {
                    for event in &mut events {
                        if source.custom_color.is_some() || event.color.is_none() {
                            event.color = Some(default.clone());
                        }
                    }
                }
                for event in &mut events {
                    let name = rules.resolve(&source.id, &event.title);
                    if name != event.title {
                        event.display_name = Some(name.to_owned());
                    }
                }
                Some(events)
            })
            .flatten()
            .collect();
        match mode {
            DisplayMode::Calendar => sort_events(&mut events),
            DisplayMode::Agenda => {
                events.sort_by(|a, b| a.chronological_key().cmp(&b.chronological_key()));
            }
        }
        events
    }
}

#[cfg(feature = "google-validation")]
pub fn google_preview(
    now: DateTime<Local>,
    events: &BTreeMap<NaiveDate, Vec<Event>>,
    colors: &DayColors,
    appearance: AppearanceSettings,
) -> impl IntoView + use<> {
    let weeks = rolling_weeks(now.date_naive(), |date| {
        let mut events = events.get(&date).cloned().unwrap_or_default();
        apply_colors(&mut events, date, colors);
        events
    });
    let header = CalendarHeader {
        refresh: None,
        source_label: Some("Google color preview · Family"),
        issues: None,
        legend: Vec::new(),
    };
    display_page(
        weeks,
        None,
        None,
        now.date_naive(),
        (&WeatherSnapshot::Unavailable, TemperatureUnit::Fahrenheit),
        now,
        header,
        AppearanceSettings {
            display_mode: DisplayMode::Calendar,
            ..appearance
        },
        Sidebar::default(),
        false,
        &[],
        &Menus::default(),
        &Mappings::default(),
    )
}

fn apply_colors(events: &mut [Event], date: NaiveDate, colors: &DayColors) {
    if let Some(colors) = colors.get(&date) {
        for (&index, color) in colors {
            if let Some(event) = events.get_mut(index) {
                event.color = Some(color.clone());
            }
        }
    }
}

fn display_page<const N: usize>(
    weeks: [Week; N],
    household: Option<&HouseholdSidebar>,
    sidebar_weeks: Option<&[Week; N]>,
    anchor: NaiveDate,
    forecast: (&WeatherSnapshot, TemperatureUnit),
    now: DateTime<Local>,
    header: CalendarHeader,
    appearance: AppearanceSettings,
    sidebar: Sidebar,
    wrap_event_titles: bool,
    countdowns: &[DisplayCountdown<'_>],
    meals: &Menus<'_>,
    names: &Mappings,
) -> impl IntoView + use<N> {
    let today = now.date_naive();
    let typography = appearance.typography;
    let display_mode = appearance.display_mode;
    let (display_start, _) = crate::remote::date_range(display_mode, anchor);
    let is_calendar = display_mode == DisplayMode::Calendar;
    let modules = sidebar.modules(display_mode);
    let wrap_event_titles = is_calendar && wrap_event_titles;
    let accent = appearance.calendar_accent.as_deref();
    let show_wall_version = appearance.show_wall_version;
    let appearance = appearance.at(now);
    let CalendarHeader {
        refresh,
        source_label,
        issues,
        legend,
    } = header;
    let mut board_style = board_style(&appearance, typography, accent);
    let agenda_panel = sidebar::panel(
        sidebar_weeks.unwrap_or(&weeks),
        sidebar,
        modules,
        now,
        household,
    );
    let with_sidebar = agenda_panel.is_some();
    if with_sidebar {
        let width = if modules.has_calendar_modules() {
            20
        } else {
            16
        };
        board_style.push_str(&format!(";--sidebar-width:{width}%"));
    }
    let schools = meals::school_menus(meals);
    let (content, fit) = calendar_content(
        &weeks,
        display_mode,
        anchor,
        today,
        typography,
        with_sidebar,
        wrap_event_titles,
        &schools,
        names,
    );
    let weather_panel = weather::panel(forecast.0, now, forecast.1);
    let countdown_panel = countdowns::panel(countdowns, now, names);

    view! {
        <!DOCTYPE html>
        <html lang="en">
            <head>
                <meta charset="utf-8"/>
                <meta name="viewport" content="width=device-width, initial-scale=1"/>
                {refresh.map(|refresh| view! {
                    <meta name="rustywall-refresh" content=refresh.to_string()/>
                    <noscript><meta http-equiv="refresh" content=refresh.to_string()/></noscript>
                })}
                <title>"RustyWall"</title>
                {favicons(false)}
                <link rel="stylesheet" href="/style.css"/>
                <style id="calendar-week-fit">{fit}</style>
                {wrap_event_titles.then(|| view! {
                    <script inner_html=r#"document.documentElement.classList.add("event-wrap-pending");"#></script>
                })}
                {(!is_calendar).then(|| view! {
                    <script inner_html=r#"document.documentElement.classList.add("weekly-agenda-pending");"#></script>
                })}
                <script defer src="/display.js"></script>
            </head>
            <body class="wall-display">
                <main class="board" class:board-with-sidebar=with_sidebar
                    data-display-mode=display_mode.key()
                    data-household-version=household.map(|sidebar| sidebar.version.clone())
                    data-display-start=display_start.to_string()
                    data-background=appearance.background data-season=appearance.season
                    data-light=appearance.light style=board_style
                    data-custom-accent=accent.is_some().then_some("")
                    data-header-enlarged=(typography.header.factor() > 1.0).then_some("")
                    data-calendar-enlarged=(typography.calendar.factor() > 1.0).then_some("")>
                    <header class="board-header">
                        {board_heading(now, false, legend)}
                        {countdown_panel}
                        <div class="board-side">
                                {weather_panel}
                                {source_label.map(|label| view! {
                                    <div class="board-key">
                                        <span class="source-label" title=issues>{label}</span>
                                    </div>
                                })}
                        </div>
                    </header>
                    {content}
                    {agenda_panel}
                    {show_wall_version.then(|| view! {
                        <small class="wall-version">{concat!("v", env!("CARGO_PKG_VERSION"))}</small>
                    })}
                </main>
            </body>
        </html>
    }
}

fn board_style(
    appearance: &crate::appearance::Appearance,
    typography: Typography,
    accent: Option<&str>,
) -> String {
    let mut style = format!(
        "--scenery-shade:{:.3};--scenery-warmth:{:.1}%;{}",
        appearance.shade,
        appearance.warmth,
        typography_style(typography),
    );
    if let Some(accent) = accent {
        style.push_str(&format!(";--calendar-accent:{accent}"));
    }
    style
}

fn calendar_content<const N: usize>(
    weeks: &[Week; N],
    display_mode: DisplayMode,
    anchor: NaiveDate,
    today: NaiveDate,
    typography: Typography,
    with_sidebar: bool,
    wrap_event_titles: bool,
    schools: &[meals::SchoolMenu<'_>],
    names: &Mappings,
) -> (AnyView, String) {
    match display_mode {
        DisplayMode::Calendar => {
            let (calendar, fit) = calendar_grid(
                weeks,
                typography,
                with_sidebar,
                wrap_event_titles,
                today,
                false,
            );
            let start = weeks
                .first()
                .map_or_else(|| crate::calendar::week_start(anchor), |week| week[0].date);
            let footer = meals::footer(schools, start, today, names);
            (
                view! { <div class="calendar-layout">{calendar}{footer}</div> }.into_any(),
                fit,
            )
        }
        DisplayMode::Agenda => (
            weekly_agenda::view(weeks, anchor, today, schools, names).into_any(),
            String::new(),
        ),
    }
}

fn calendar_grid<const N: usize>(
    weeks: &[Week; N],
    typography: Typography,
    with_sidebar: bool,
    wrap_event_titles: bool,
    today: NaiveDate,
    interactive: bool,
) -> (impl IntoView + use<N>, String) {
    let grid = GridMetrics::new(typography.calendar);
    let dimensions = format!(
        "--weekday-header:{WEEKDAY_HEADER}rem;--day-header:{DAY_HEADER}rem;\
         --day-bottom:{DAY_BOTTOM}rem;--event-slot:{}rem;",
        grid.event_slot,
    );
    let layouts = weeks.each_ref().map(layout_week);
    let fit = if interactive {
        String::new()
    } else {
        week_fit_rules(&layouts, grid)
    };
    let weekdays = weeks.first().map_or(WEEKDAYS, |week| {
        week.each_ref()
            .map(|day| WEEKDAYS[day.date.weekday().num_days_from_sunday() as usize])
    });
    let content = view! {
        <div class="calendar-viewport" role="region" aria-label="Rolling calendar" tabindex="0" style=dimensions
            data-wrap-event-titles=wrap_event_titles.then_some("")>
            <div class="calendar-grid">
                <div class="weekdays" aria-hidden="true">
                    {weekdays.into_iter().map(|day| view! {
                        {if interactive {
                            view! { <span>{&day[..3]}</span> }.into_any()
                        } else if with_sidebar || typography.calendar.factor() > 1.0 {
                            view! {
                                <span>
                                    <span class="weekday-full">{day}</span>
                                    <span class="weekday-short">{&day[..3]}</span>
                                    <span class="weekday-initial">{&day[..1]}</span>
                                </span>
                            }.into_any()
                        } else {
                            view! { <span>{day}</span> }.into_any()
                        }}
                    }).collect_view()}
                </div>
                <div class="weeks">
                    {weeks.iter().zip(layouts).enumerate().map(|(index, (week, layout))| {
                        week_view(week, layout, grid, today, index == 0, interactive)
                    }).collect_view()}
                </div>
            </div>
        </div>
    };
    (content, fit)
}

fn legend_entries(sources: &[Source], custom: Option<&[LegendPreference]>) -> Vec<LegendEntry> {
    if let Some(custom) = custom {
        return custom
            .iter()
            .map(|entry| LegendEntry {
                name: entry.label.clone(),
                category: Category::Feed,
                accent: Some(entry.color.as_str().to_owned()),
            })
            .collect();
    }
    if sources.is_empty() {
        return Category::ALL
            .into_iter()
            .map(|category| LegendEntry {
                name: category.label().to_owned(),
                category,
                accent: None,
            })
            .collect();
    }

    sources
        .iter()
        .enumerate()
        .map(|(index, source)| {
            let name = source.name();
            let name = match &source.id {
                SourceId::Google(id) if name == id && source.label.is_none() => {
                    format!("Google Calendar {}", index + 1)
                }
                _ => name.to_owned(),
            };
            LegendEntry {
                name,
                category: Category::Feed,
                accent: source.calendar_color().map(|color| color.accent),
            }
        })
        .collect()
}

fn calendar_legend(entries: Vec<LegendEntry>) -> impl IntoView {
    view! {
        <ul class="legend" role="list" aria-label="Calendar colors">
            {entries.into_iter().map(|entry| {
                let color = entry.accent.as_deref().map(event_accent_style);
                view! { <li class=entry.category.class() style=color>{entry.name}</li> }
            }).collect_view()}
        </ul>
    }
}

fn typography_style(typography: Typography) -> String {
    format!(
        "--header-font-scale:{};--calendar-font-scale:{};--sidebar-font-scale:{};\
         --school-menus-font-scale:{};--grid-event-leading:{EVENT_LEADING}rem;\
         --event-row-gap:{EVENT_ROW_GAP}rem",
        typography.header.factor(),
        typography.calendar.factor(),
        typography.sidebar.factor(),
        typography.school_menus.factor(),
    )
}

fn board_heading(now: DateTime<Local>, preview: bool, legend: Vec<LegendEntry>) -> impl IntoView {
    let date = now.date_naive();
    let date = view! {
        <time datetime=date.to_string()>{date.format("%A, %B %-d").to_string()}</time>
    };
    view! {
        <div class="board-heading">
            <time class="board-time" datetime=now.to_rfc3339()>
                {now.format("%-I:%M").to_string()}
                <span class="clock-period">{now.format("%p").to_string()}</span>
            </time>
            {if preview {
                view! { <span class="board-date">{date}</span> }.into_any()
            } else {
                view! { <h1 class="board-date">{date}</h1> }.into_any()
            }}
            {(!legend.is_empty()).then(|| calendar_legend(legend))}
        </div>
    }
}

fn typography_preview(typography: Typography, now: DateTime<Local>) -> impl IntoView {
    let today = now.date_naive();
    let events = sample_events(today);
    let sample = events.iter().find(|event| event.start.is_some());
    let event = sample.map(|event| {
        event_view(
            PlacedEvent {
                event,
                first_column: 0,
                last_column: 0,
                slot: 0,
            },
            today,
            today,
            false,
        )
    });
    let weeks = rolling_weeks(today, |date| {
        sample
            .filter(|_| date == today)
            .cloned()
            .into_iter()
            .collect()
    });
    view! {
        <div class="board typography-preview" data-background="none" style=typography_style(typography)
            role="group" aria-label="Typography preview">
            <div class="board-header">{board_heading(now, true, Vec::new())}</div>
            <div class="agenda">{sidebar::today_module(&weeks, &now, true)}</div>
            <ul class="calendar-grid" role="list">{event}</ul>
            <div class="school-meals">{meals::meal(crate::meals::Kind::Lunch, "Pasta and roasted vegetables".into(), None)}</div>
        </div>
    }
}

struct PlacedEvent<'a> {
    event: &'a Event,
    first_column: usize,
    last_column: usize,
    slot: usize,
}

struct WeekLayout<'a> {
    events: Vec<PlacedEvent<'a>>,
    slots: usize,
}

#[derive(Clone, Copy)]
struct GridMetrics {
    event_slot: f32,
}

impl GridMetrics {
    fn new(scale: FontScale) -> Self {
        // Preserve the default row until the larger line box needs more room.
        let line_box = EVENT_LEADING * scale.factor();
        Self {
            event_slot: EVENT_SLOT.max(line_box + EVENT_ROW_GAP + 0.25),
        }
    }

    fn week_height(self, slots: usize) -> f32 {
        DAY_HEADER + DAY_BOTTOM + self.event_slot * slots as f32
    }
}

fn layout_week(week: &Week) -> WeekLayout<'_> {
    let first_date = week[0].date;
    let last_date = week[DAYS_PER_WEEK - 1].date;
    let mut events = Vec::new();
    for (column, day) in week.iter().enumerate() {
        for event in &day.events {
            let last_column = match event.span {
                Some(span) if day.date == span.first.max(first_date) => {
                    (span.last.min(last_date) - first_date).num_days() as usize
                }
                Some(_) => continue,
                None => column,
            };
            events.push(PlacedEvent {
                event,
                first_column: column,
                last_column,
                slot: 0,
            });
        }
    }

    // Place longer bars first when they start on the same date. Single-day
    // entries keep their existing order within each day below the bars.
    events.sort_by_key(|placed| {
        (
            placed.event.span.is_none(),
            placed
                .event
                .span
                .map(|span| (span.first, Reverse(span.last))),
        )
    });

    let mut span_ends = Vec::new();
    let mut day_slots = [0; DAYS_PER_WEEK];
    for placed in &mut events {
        let slot = if placed.event.span.is_some() {
            // Bars are ordered by start date, so only the last column used in
            // a lane can conflict with the next bar.
            let slot = span_ends
                .iter()
                .position(|&end| end < placed.first_column)
                .unwrap_or(span_ends.len());
            if slot == span_ends.len() {
                span_ends.push(placed.last_column);
            } else {
                span_ends[slot] = placed.last_column;
            }
            slot
        } else {
            day_slots[placed.first_column]
        };
        for depth in &mut day_slots[placed.first_column..=placed.last_column] {
            *depth = (*depth).max(slot + 1);
        }
        placed.slot = slot;
    }

    let slots = day_slots
        .into_iter()
        .max()
        .unwrap_or(0)
        .max(MIN_EVENT_SLOTS);
    WeekLayout { events, slots }
}

fn week_fit_rules(weeks: &[WeekLayout<'_>], grid: GridMetrics) -> String {
    let mut height = WEEKDAY_HEADER;
    let mut css = String::new();
    for (index, week) in weeks.iter().enumerate() {
        height += grid.week_height(week.slots);
        if index > 0 {
            let position = index + 1;
            css.push_str(&format!(
                "@container calendar (min-height:{height}rem){{.week:nth-child({position}){{display:grid}}}}"
            ));
        }
    }
    css
}

fn week_view(
    week: &Week,
    layout: WeekLayout<'_>,
    grid: GridMetrics,
    today: NaiveDate,
    first_week: bool,
    interactive: bool,
) -> impl IntoView + use<> {
    let height =
        (!interactive).then(|| format!("--week-height:{}rem", grid.week_height(layout.slots)));
    view! {
        <div class="week" style=height>
            <div class="week-days">
                {week.iter().enumerate().map(|(index, day)| {
                    day_view(day.date, today, first_week && index == 0)
                }).collect_view()}
            </div>
            {(!layout.events.is_empty()).then(|| view! {
                <ul class="week-events">
                    {layout.events.into_iter().map(|placed| {
                        let first = week[placed.first_column].date;
                        let last = week[placed.last_column].date;
                        event_view(placed, first, last, interactive)
                    }).collect_view()}
                </ul>
            })}
        </div>
    }
}

fn day_view(date: NaiveDate, today: NaiveDate, first_day: bool) -> impl IntoView + use<> {
    let heading = date.format("%A, %B %-d, %Y").to_string();
    let current = (date == today).then_some("date");
    let month = (first_day || date.day() == 1).then(|| date.format("%b").to_string());
    let class = match date.cmp(&today) {
        std::cmp::Ordering::Less => "day day-past",
        std::cmp::Ordering::Equal => "day day-today",
        std::cmp::Ordering::Greater => "day",
    };

    view! {
        <section class=class aria-label=heading>
            <time class="day-heading" datetime=date.to_string() aria-current=current>
                <span class="day-number">{date.day()}</span>
                {month.map(|name| view! { <span class="day-month">{name}</span> })}
                {(date == today).then(|| view! { <span class="today-label" aria-hidden="true">"Today"</span> })}
            </time>
        </section>
    }
}

fn event_view(
    placed: PlacedEvent<'_>,
    first: NaiveDate,
    last: NaiveDate,
    interactive: bool,
) -> impl IntoView + use<> {
    let event = placed.event;
    let color = event.color.as_ref();
    let label = match event.start {
        Some(time) => format!(
            "{} · {} · {}",
            time.format("%-I:%M %p"),
            event.name(),
            event.category.label()
        ),
        None => {
            let time_label = if event.continues {
                "Continues"
            } else {
                "All day"
            };
            format!(
                "{} · {time_label} · {}",
                event.name(),
                event.category.label()
            )
        }
    };
    let class = format!("event {}", event.category.class());
    let date_label = event.span.map_or_else(
        || first.format("%A, %B %-d").to_string(),
        |span| {
            format!(
                "{}–{}",
                span.first.format("%b %-d"),
                span.last.format("%b %-d")
            )
        },
    );
    let aria_label = format!("{label} · {date_label}");
    let label = if event.span.is_some() {
        &aria_label
    } else {
        &label
    };
    let tooltip = color.map_or_else(
        || label.to_owned(),
        |color| format!("{label} · {}", color.detail),
    );
    let mut style = format!(
        "grid-column:{} / {};grid-row:{};",
        placed.first_column + 1,
        placed.last_column + 2,
        placed.slot + 1,
    );
    if let Some(color_style) = event_color_style(color) {
        style.push_str(&color_style);
    }
    let continues_from = event
        .span
        .is_some_and(|span| span.first < first)
        .then_some("true");
    let continues_to = event
        .span
        .is_some_and(|span| span.last > last)
        .then_some("true");
    let title = event.name().to_owned();
    let content = view! {
        {event.start.map(|time| view! {
            <time class="event-time" datetime=time.format("%H:%M").to_string()>
                {time.format("%-I:%M %p").to_string()}
            </time>
        })}
        <span class="event-title">{title.clone()}</span>
    };
    let content = if interactive {
        let when = tablet::event_when(event, first);
        view! {
            <button class="tablet-event" type="button" data-tablet-event
                aria-haspopup="dialog" aria-label=aria_label.clone()
                data-event-title=title data-event-when=when>
                {content}
            </button>
        }
        .into_any()
    } else {
        content.into_any()
    };
    view! {
        <li class=class data-continues-from=continues_from
            data-continues-to=continues_to data-event-span=event.span.is_some().then_some("")
            style=style title=(!interactive).then_some(tooltip) aria-label=(!interactive).then_some(aria_label)>
            {content}
        </li>
    }
}

fn event_color_style(color: Option<&EventColor>) -> Option<String> {
    color.map(|color| event_accent_style(&color.accent))
}

fn event_accent_style(accent: &str) -> String {
    format!("--event-color:{accent}")
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::{Days, TimeZone};

    use super::*;
    use crate::ics;

    #[test]
    fn displays_the_local_date_and_clock_and_refreshes_at_the_next_minute() {
        let now = Local.with_ymd_and_hms(2026, 11, 24, 8, 36, 37).unwrap();
        let html = page_at(None, &WeatherSnapshot::Unavailable, now).to_html();
        assert!(html.contains(">Tuesday, November 24</time>"));
        assert!(html.contains(">8:36"));
        assert!(html.contains(r#"<span class="clock-period">AM</span>"#));
        assert!(html.contains(r#"name="rustywall-refresh" content="23""#));
        assert!(html.contains(r#"<noscript><meta http-equiv="refresh" content="23"></noscript>"#));
        assert!(html.contains(r#"src="/display.js""#));
        assert!(html.contains("<span>Tuesday</span>"));
        assert_eq!(html.matches(r#"class="today-label""#).count(), 1);
        assert!(!html.contains(r#"href="/settings""#));
        assert!(html.contains(">Wednesday</span>"));
        assert!(!html.contains("Family calendar"));
    }

    #[test]
    fn fits_weeks_to_the_space_used_by_the_contiguous_grid() {
        let date = NaiveDate::from_ymd_opt(2026, 11, 24).unwrap();
        let weeks = rolling_weeks(date, |_| Vec::new());
        let css = week_fit_rules(
            &weeks.each_ref().map(layout_week),
            GridMetrics::new(FontScale::default()),
        );
        assert!(css.contains("min-height:16.75rem"));
        assert!(css.contains("min-height:31rem"));
    }

    #[test]
    fn enlarged_event_rows_update_the_height_needed_for_busy_weeks() {
        let date = NaiveDate::from_ymd_opt(2026, 11, 24).unwrap();
        let event = Event::feed_on("A very long event title", None, date, date, date);
        let weeks = rolling_weeks(date, |day| {
            if day == date {
                vec![event.clone(); 14]
            } else {
                Vec::new()
            }
        });
        let layouts = weeks.each_ref().map(layout_week);
        assert_eq!(layouts[0].slots, 14);
        let minimum = GridMetrics::new(75.try_into().unwrap());
        let default = GridMetrics::new(FontScale::default());
        let maximum = GridMetrics::new(150.try_into().unwrap());
        assert_eq!(minimum.event_slot, default.event_slot);
        assert!(maximum.event_slot > default.event_slot);
        assert!(maximum.event_slot - EVENT_ROW_GAP >= EVENT_LEADING * 1.5);
        let two_weeks = WEEKDAY_HEADER + maximum.week_height(14) + maximum.week_height(2);
        assert!(week_fit_rules(&layouts, maximum).contains(&format!("min-height:{two_weeks}rem")));
    }

    #[test]
    fn multi_day_occurrences_span_week_columns_and_keep_overlaps_separate() {
        let now = Local.with_ymd_and_hms(2026, 11, 24, 8, 36, 37).unwrap();
        let first = NaiveDate::from_ymd_opt(2026, 11, 22).unwrap();
        let input = b"BEGIN:VCALENDAR
VERSION:2.0
BEGIN:VEVENT
UID:break
DTSTART;VALUE=DATE:20261121
DTEND;VALUE=DATE:20261130
SUMMARY:School break
END:VEVENT
BEGIN:VEVENT
UID:another-break
DTSTART;VALUE=DATE:20261128
DTEND;VALUE=DATE:20261202
SUMMARY:School break
END:VEVENT
BEGIN:VEVENT
UID:midweek
DTSTART;VALUE=DATE:20261125
DTEND;VALUE=DATE:20261127
SUMMARY:Midweek trip
END:VEVENT
BEGIN:VEVENT
UID:overnight
DTSTART:20261127T230000
DURATION:PT3H
SUMMARY:Overnight
END:VEVENT
BEGIN:VEVENT
UID:practice
DTSTART:20261128T110000
SUMMARY:Practice
END:VEVENT
END:VCALENDAR
";
        let mut data = ics::parse(input, first, first + Days::new(28)).unwrap();
        data.default_color = Some(EventColor {
            accent: "#aa4455".to_owned(),
            detail: "Calendar color".to_owned(),
        });
        let weeks = rolling_weeks(now.date_naive(), |date| {
            data.events.get(&date).cloned().unwrap_or_default()
        });
        let layout = weeks.each_ref().map(layout_week);
        let positions = |week: &WeekLayout<'_>| {
            week.events
                .iter()
                .map(|event| (event.first_column, event.last_column, event.slot))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            positions(&layout[0]),
            [(0, 6, 0), (3, 4, 1), (5, 6, 1), (6, 6, 2), (6, 6, 3)]
        );
        assert_eq!(positions(&layout[1]), [(0, 0, 0), (0, 2, 1)]);
        assert_eq!(layout[0].slots, 4);

        let snapshot = Snapshot::loaded(Arc::new(data));
        let html = page_at(Some(&snapshot), &WeatherSnapshot::Unavailable, now).to_html();
        assert_eq!(
            html.matches(r#"class="event-title">School break"#).count(),
            4
        );
        assert_eq!(html.matches(r#"class="event-title">Overnight"#).count(), 1);
        assert!(html.contains(r#"data-continues-from="true" data-continues-to="true""#));
        assert!(html.contains(r#"grid-column:6 / 8;grid-row:2;"#));
        assert!(html.contains("11:00 PM</time>"));
        assert_eq!(html.matches("--event-color:#aa4455").count(), 7);
    }

    #[test]
    fn weekly_agenda_starts_today_and_shows_occurrences_in_date_and_time_order() {
        let now = Local.with_ymd_and_hms(2026, 11, 28, 8, 0, 0).unwrap();
        let today = now.date_naive();
        let mut input = String::from("BEGIN:VCALENDAR\nVERSION:2.0\n");
        for (id, dates, title) in [
            ("early", "DTSTART:20261128T080000", "Early practice"),
            ("late", "DTSTART:20261128T140000", "Afternoon practice"),
            (
                "break",
                "DTSTART;VALUE=DATE:20261128\nDTEND;VALUE=DATE:20261207",
                "Original break",
            ),
            (
                "preview-span",
                "DTSTART;VALUE=DATE:20261208\nDTEND;VALUE=DATE:20261211",
                "Preview trip",
            ),
            ("next", "DTSTART:20261210T170000", "Winter concert"),
            (
                "boundary",
                "DTSTART;VALUE=DATE:20261211",
                "Last preview day",
            ),
            (
                "outside",
                "DTSTART;VALUE=DATE:20261212",
                "Outside the preview",
            ),
        ] {
            input.push_str(&format!(
                "BEGIN:VEVENT\nUID:{id}\n{dates}\nSUMMARY:{title}\nEND:VEVENT\n"
            ));
        }
        input.push_str("END:VCALENDAR\n");
        let mut data = ics::parse(input.as_bytes(), today, today + Days::new(15)).unwrap();
        let color = EventColor {
            accent: "#aa4455".into(),
            detail: "Native color".into(),
        };
        for event in data
            .events
            .values_mut()
            .flatten()
            .filter(|event| event.title == "Original break")
        {
            event.color = Some(color.clone());
        }
        let sources = fixture_sources(Some(&Snapshot::loaded(Arc::new(data))));
        let names = Mappings(vec![crate::display_names::CalendarNames {
            source: sources[0].id.clone(),
            calendar: "Fixture".into(),
            titles: BTreeMap::from([("Original break".into(), "School break".into())]),
        }]);
        let html = page_at_with_colors(
            &sources,
            (&WeatherSnapshot::Fixture, TemperatureUnit::Fahrenheit),
            now,
            None,
            AppearanceSettings {
                display_mode: DisplayMode::Agenda,
                show_calendar_legend: true,
                ..AppearanceSettings::default()
            },
            Sidebar::default(),
            false,
            &Selections::new(),
            &Menus::default(),
            &names,
            None,
        )
        .to_html();
        let (_, agenda) = html.split_once(r#"aria-label="Weekly agenda""#).unwrap();
        let (daily, preview) = agenda.split_once("<h2>Next week</h2>").unwrap();
        assert!(daily.contains(r#"datetime="2026-11-28" aria-current="date""#));
        assert!(daily.contains(r#"<h2 aria-label="Saturday">"#));
        assert_eq!(
            daily
                .matches(r#"class="weekly-agenda-today-label""#)
                .count(),
            1
        );
        assert!(
            daily.contains(r#"<time datetime="08:00" class="weekly-agenda-when">8:00 AM</time>"#)
        );
        assert!(daily.contains(r#"datetime="2026-12-04""#));
        assert!(!daily.contains(r#"datetime="2026-12-05""#));
        assert_eq!(daily.matches("School break").count(), 7);
        assert_eq!(preview.matches("School break").count(), 1);
        assert_eq!(preview.matches("Preview trip").count(), 1);
        assert_eq!(agenda.matches("--event-color:#aa4455").count(), 8);
        assert!(!agenda.contains("Original break"));
        assert!(daily.find("School break") < daily.find("Early practice"));
        assert!(daily.find("Early practice") < daily.find("Afternoon practice"));
        assert!(preview.contains("Dec 5–Dec 11"));
        assert!(preview.contains(r#"datetime="2026-12-05">Sat · Dec 5</time>"#));
        assert!(preview.contains(r#"datetime="2026-12-10">Thu · Dec 10</time>"#));
        let time = preview
            .find(r#"datetime="17:00" class="agenda-time">5:00 PM"#)
            .unwrap();
        assert!(time < preview.find("Winter concert").unwrap());
        assert!(preview.find("Winter concert") < preview.find("Last preview day"));
        assert!(!preview.contains("Outside the preview"));
        assert!(html.contains(r#"aria-label="Calendar colors""#));
        assert!(html.contains(r#"class="board-header""#));
    }

    #[test]
    fn school_meals_follow_dated_cards_and_stay_inside_the_calendar_column() {
        use crate::{
            appearance::Lighting,
            chores::{Definition, Household, Member, Repeat},
            feed::SourceId,
            meals::School,
            settings::SidebarModules,
        };

        let now = Local.with_ymd_and_hms(2026, 12, 30, 8, 0, 0).unwrap();
        let today = now.date_naive();
        let feed = |name: &str, entries: &[(&str, &str)]| {
            let mut input = String::from("BEGIN:VCALENDAR\nVERSION:2.0\n");
            for (index, (date, title)) in entries.iter().enumerate() {
                input.push_str(&format!(
                    "BEGIN:VEVENT\nUID:{index}\nDTSTART;VALUE=DATE:{date}\nSUMMARY:{title}\nEND:VEVENT\n"
                ));
            }
            input.push_str("END:VCALENDAR\n");
            Source {
                id: SourceId::Ics(name.into()),
                snapshot: Snapshot::loaded(Arc::new(
                    ics::parse(
                        input.as_bytes(),
                        today - Days::new(7),
                        today + Days::new(14),
                    )
                    .unwrap(),
                )),
                label: None,
                fallback_name: None,
                custom_color: None,
            }
        };
        let events = [feed("events", &[("20261230", "Concert rehearsal"); 9])];
        let school_sources = [
            feed(
                "breakfast",
                &[(
                    "20261230",
                    "Blueberry pancakes with cinnamon apples and vanilla yogurt",
                )],
            ),
            feed(
                "lunch",
                &[
                    ("20261230", "Tomato soup"),
                    ("20270102", "Weekend entry"),
                    ("20270104", "Pasta"),
                ],
            ),
            feed("west_lunch", &[("20261231", "Vegetable wraps")]),
        ];
        let schools = [
            School {
                id: "east".into(),
                name: "East School".into(),
                enabled: true,
                breakfast: Some(school_sources[0].id.clone()),
                lunch: Some(school_sources[1].id.clone()),
            },
            School {
                id: "west".into(),
                name: "West School".into(),
                enabled: true,
                breakfast: None,
                lunch: Some(school_sources[2].id.clone()),
            },
        ];
        let menus = Menus {
            schools: &schools,
            calendars: &[],
            feeds: &school_sources,
        };
        let mut household = Household::default();
        household.set_options(true, true, true);
        household.members.push(Member {
            id: "member".into(),
            name: "Lucy".into(),
            color: "#a84bd1".into(),
        });
        household.definitions.push(Definition {
            id: "dishwasher".into(),
            title: "Empty the dishwasher".into(),
            assigned: Some("member".into()),
            repeat: Repeat::Daily,
            days: 0,
            stars: 2,
            enabled: true,
        });
        household.administer_rewards(
            serde_json::from_value(serde_json::json!({ "action": "save_family", "title": "Family outing", "value": 20 })).unwrap(),
            now.to_utc(),
        ).unwrap();
        let render = |display_mode, modules, lighting, anchor, menus: &Menus<'_>| {
            page(
                DisplayData {
                    sources: &events,
                    forecast: (&WeatherSnapshot::Unavailable, TemperatureUnit::Fahrenheit),
                    appearance: AppearanceSettings {
                        display_mode,
                        lighting,
                        typography: Typography {
                            school_menus: 125.try_into().unwrap(),
                            ..Typography::default()
                        },
                        ..AppearanceSettings::default()
                    },
                    sidebar: Sidebar {
                        calendar: modules,
                        agenda: modules,
                        ..Sidebar::default()
                    },
                    wrap_event_titles: false,
                    selections: &Selections::new(),
                    colors: None,
                    meals: menus,
                    names: &Mappings::default(),
                    custom_legend: None,
                    household: &household,
                },
                now,
                anchor,
            )
            .to_html()
        };
        let off = SidebarModules::default();
        let chores = SidebarModules {
            chores: true,
            ..off
        };
        let rewards = SidebarModules {
            rewards: true,
            ..off
        };
        let chores_and_rewards = SidebarModules {
            chores: true,
            ..rewards
        };
        let today_and_chores = SidebarModules {
            today: true,
            ..chores
        };
        let upcoming = SidebarModules {
            today: true,
            upcoming: true,
            ..off
        };
        for (modules, width) in [
            (off, None),
            (chores, Some(16)),
            (rewards, Some(16)),
            (chores_and_rewards, Some(16)),
            (today_and_chores, Some(20)),
            (upcoming, Some(20)),
        ] {
            let html = render(DisplayMode::Calendar, modules, Lighting::Day, today, &menus);
            if let Some(width) = width {
                assert!(html.contains(&format!("--sidebar-width:{width}%")));
            } else {
                assert!(!html.contains("--sidebar-width"));
            }
            let (calendar, rest) = html
                .split_once(r#"<div class="calendar-layout">"#)
                .unwrap()
                .1
                .split_once("</footer></div>")
                .unwrap();
            assert!(calendar.contains(r#"class="calendar-viewport""#));
            assert!(calendar.contains(r#"class="school-meals school-meals-multiple""#));
            assert!(calendar.split('<').any(|tag| tag.starts_with("li ")
                && tag.contains("grid-column:4")
                && tag.contains(r#"aria-label="Wednesday, Dec 30""#)));
            assert!(!calendar.contains("Weekend entry"));
            assert!(!calendar.contains("Pasta"));
            assert_eq!(rest.contains(r#"aria-label="Sidebar""#), modules != off);
            assert_eq!(rest.contains("Empty the dishwasher"), modules.chores);
            assert_eq!(rest.contains("Family outing"), modules.rewards);
        }

        for (modules, lighting) in [(off, Lighting::Day), (chores_and_rewards, Lighting::Night)] {
            let html = render(DisplayMode::Agenda, modules, lighting, today, &menus);
            assert!(!html.contains("<footer class=\"school-meals"));
            let (_, agenda) = html.split_once(r#"aria-label="Weekly agenda""#).unwrap();
            let card = |date: &str| {
                agenda
                    .split(r#"<section class="weekly-agenda-card"#)
                    .find(|card| card.contains(&format!(r#"datetime="{date}""#)))
                    .unwrap()
            };
            let busy = card("2026-12-30");
            let breakfast = busy.find("Blueberry pancakes").unwrap();
            let lunch = busy.find("Tomato soup").unwrap();
            assert_eq!(busy.matches("Concert rehearsal").count(), 9);
            assert!(busy.find("Concert rehearsal").unwrap() < breakfast && breakfast < lunch);
            let lunch_only = card("2026-12-31");
            assert!(lunch_only.contains("Vegetable wraps"));
            assert!(lunch_only.contains("No events"));
            assert!(!lunch_only.contains(r#"data-meal="breakfast""#));
            assert!(!card("2027-01-01").contains("weekly-agenda-meals"));
            assert!(!card("2027-01-02").contains("weekly-agenda-meals"));
            assert!(card("2027-01-04").contains("Pasta"));
        }
        let render_tablet = |destination| {
            tablet::page(
                DisplayData {
                    sources: &events,
                    forecast: (&WeatherSnapshot::Fixture, TemperatureUnit::Fahrenheit),
                    appearance: AppearanceSettings::default(),
                    sidebar: Sidebar::default(),
                    wrap_event_titles: true,
                    selections: &Selections::new(),
                    colors: None,
                    meals: &menus,
                    names: &Mappings::default(),
                    custom_legend: None,
                    household: &household,
                },
                now,
                serde_json::from_value(destination).unwrap(),
            )
            .to_html()
        };
        let grid = render_tablet(serde_json::json!({"view": "calendar"}));
        assert!(grid.contains(">December 2026</h1>"));
        assert!(
            grid.contains("data-wrap-event-titles") && grid.contains("data-tablet-event-dialog")
        );
        assert_eq!(grid.matches(r#"class="week""#).count(), 4);
        assert_eq!(
            grid.matches(r#"data-event-title="Concert rehearsal""#)
                .count(),
            9
        );
        assert!(grid.contains("Wednesday, December 30, 2026 · All day"));
        assert!(!grid.contains("calendar-week-fit") && !grid.contains("weather-current"));
        assert!(!grid.contains("Tomato soup"));
        for destination in [
            serde_json::json!({"view": "home"}),
            serde_json::json!({"view": "calendar", "mode": "agenda"}),
        ] {
            assert!(render_tablet(destination).contains("Tomato soup"));
        }

        let disabled = render(
            DisplayMode::Agenda,
            off,
            Lighting::Day,
            today,
            &Menus::default(),
        );
        assert!(!disabled.contains("weekly-agenda-meals"));
    }

    #[test]
    fn renders_feed_only_and_escapes_event_text() {
        let today = Local::now().date_naive();
        let calendar = format!(
            "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:test\n\
            DTSTART;VALUE=DATE:{}\nSUMMARY:<script>example</script>\nEND:VEVENT\nEND:VCALENDAR\n",
            today.format("%Y%m%d")
        );
        let data = ics::parse(calendar.as_bytes(), today, today + Days::new(1)).unwrap();
        let html = page(
            DisplayData {
                sources: &fixture_sources(Some(&Snapshot::loaded(Arc::new(data)))),
                forecast: (&WeatherSnapshot::Unavailable, TemperatureUnit::Fahrenheit),
                appearance: AppearanceSettings::default(),
                sidebar: Sidebar::default(),
                wrap_event_titles: false,
                selections: &Selections::new(),
                colors: None,
                meals: &Menus::default(),
                names: &Mappings::default(),
                custom_legend: None,
                household: &crate::chores::Household::default(),
            },
            Local::now(),
            today,
        )
        .to_html();
        assert!(!html.contains("source-label"));
        assert!(html.contains("&lt;script&gt;example&lt;/script&gt;"));
        assert!(!html.contains("<script>example</script>"));
        assert!(!html.contains("Sample events"));
    }

    #[test]
    fn agenda_uses_resolved_event_and_calendar_colors_from_each_source() {
        use crate::calendar::{CalendarData, Occurrence, Stamp};

        let now = Local.with_ymd_and_hms(2026, 11, 30, 12, 0, 0).unwrap();
        let today = now.date_naive();
        let color = |accent: &str| EventColor {
            accent: accent.into(),
            detail: "Google color".into(),
        };
        let source = |id, date, events: &[(&str, Option<&str>)]| {
            let mut data = CalendarData {
                default_color: Some(color("#8956a4")),
                ..CalendarData::default()
            };
            for &(title, override_color) in events {
                data.add(
                    Occurrence {
                        untitled: false,
                        id: None,
                        title: title.into(),
                        start: Stamp::Date(date),
                        end: None,
                        color: override_color.map(color),
                    },
                    today,
                    today + Days::new(8),
                );
            }
            Source {
                id: crate::feed::SourceId::Google(String::from(id)),
                label: None,
                fallback_name: None,
                custom_color: None,
                snapshot: Snapshot::loaded(Arc::new(data)),
            }
        };
        let mut first = source(
            "family",
            today,
            &[("School day", Some("#ad4221")), ("Family event", None)],
        );
        first.custom_color =
            Some(crate::settings::CalendarColor::try_from("#1144aa".to_owned()).unwrap());
        let sources = [
            first,
            source(
                "school",
                today + Days::new(1),
                &[("Book sale", None), ("Library visit", Some("#bc6360"))],
            ),
        ];
        let html = page_at_with_colors(
            &sources,
            (&WeatherSnapshot::Unavailable, TemperatureUnit::Fahrenheit),
            now,
            None,
            AppearanceSettings::default(),
            Sidebar {
                calendar: crate::settings::SidebarModules {
                    today: true,
                    upcoming: true,
                    ..Default::default()
                },
                ..Sidebar::default()
            },
            false,
            &Selections::new(),
            &Menus::default(),
            &Mappings::default(),
            None,
        )
        .to_html();
        let (_, agenda) = html.split_once("<aside").unwrap();
        let (agenda, _) = agenda.split_once("</aside>").unwrap();
        for (event, paint) in [
            ("School day", "--event-color:#1144aa"),
            ("Family event", "--event-color:#1144aa"),
            ("Book sale", "--event-color:#8956a4"),
            ("Library visit", "--event-color:#bc6360"),
        ] {
            let (before, _) = agenda.split_once(event).unwrap();
            assert!(before.rsplit_once("<li").unwrap().1.contains(paint));
        }
        assert_eq!(html.matches("--event-color:#1144aa").count(), 4);
        assert_eq!(html.matches("--event-color:#8956a4").count(), 2);
        assert_eq!(html.matches("--event-color:#bc6360").count(), 2);
        assert!(!html.contains("--event-color:#ad4221"));
    }

    #[test]
    fn weather_stays_in_the_header_and_preserves_four_complete_weeks() {
        use crate::weather::Forecast;

        let now = Local.with_ymd_and_hms(2026, 11, 24, 8, 36, 37).unwrap();
        let html = page_at(None, &WeatherSnapshot::Fixture, now).to_html();
        let (header, calendar) = html.split_once("</header>").unwrap();
        assert!(header.contains("Sample weather"));
        assert_eq!(header.matches(r#"class="weather-period""#).count(), 5);
        assert_eq!(header.matches(r#"class="weather-icon""#).count(), 5);
        let current = header.find(r#"class="weather-current""#).unwrap();
        let daily = header.find(r#"class="weather-days""#).unwrap();
        assert!(current < daily);
        assert!(header[current..daily].contains("Today: 24° / 38°"));
        assert!(!header[daily..].contains(r#"datetime="2026-11-24""#));
        assert!(!header.contains(r#"class="weather-hours""#));
        assert!(header.contains(
            r#"class="weather-range"><span>25°</span><span aria-hidden="true">/</span><strong>37°</strong>"#
        ));
        assert!(header.contains("low 25 and high 37 degrees Fahrenheit"));
        assert_eq!(calendar.matches(r#"class="week""#).count(), 4);
        let days = calendar.matches(r#"class="day""#).count()
            + calendar.matches(r#"class="day day-"#).count();
        assert_eq!(days, 28);
        assert_eq!(calendar.matches("aria-label=\"Sunday,").count(), 4);
        assert!(calendar.contains("Sunday, November 22, 2026"));
        assert!(calendar.contains("Saturday, December 19, 2026"));
        assert_eq!(calendar.matches(r#"aria-current="date""#).count(), 1);

        let stale = WeatherSnapshot::Ready {
            forecast: Arc::new(Forecast::fixture(now)),
            stale: true,
        };
        let html = page_at(None, &stale, now).to_html();
        assert!(html.contains("Cached weather"));
        assert_eq!(html.matches(r#"class="week""#).count(), 4);

        let ready = WeatherSnapshot::Ready {
            forecast: Arc::new(Forecast::fixture(now)),
            stale: false,
        };
        let html = page_at(None, &ready, now).to_html();
        assert!(html.contains(
            r#"<small class="weather-note">Feels like 26°</small><small class="weather-note">Today: 24° / 38°</small>"#
        ));
        let celsius = weather::panel(&ready, now, TemperatureUnit::Celsius)
            .unwrap()
            .to_html();
        assert!(celsius.contains("Today: -4° / 3°"));

        let html = page_at(None, &WeatherSnapshot::Unavailable, now).to_html();
        assert!(!html.contains(r#"class="weather""#));
        assert_eq!(html.matches(r#"class="week""#).count(), 4);
    }

    #[cfg(feature = "google-validation")]
    #[test]
    fn applying_google_colors_keeps_the_regular_calendar_page() {
        let now = Local.with_ymd_and_hms(2026, 11, 24, 8, 36, 37).unwrap();
        let today = now.date_naive();
        let ics = b"BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:1\nDTSTART;VALUE=DATE:20261124\nSUMMARY:Family Event\nEND:VEVENT\nEND:VCALENDAR\n";
        let snapshot = Snapshot::loaded(Arc::new(
            crate::ics::parse(ics, today, today + Days::new(1)).unwrap(),
        ));
        let colors = BTreeMap::from([(
            today,
            BTreeMap::from([(
                0,
                EventColor {
                    accent: "#aa4455".to_owned(),
                    detail: "Google event label".to_owned(),
                },
            )]),
        )]);
        let html = page_at_with_colors(
            &fixture_sources(Some(&snapshot)),
            (&WeatherSnapshot::Fixture, TemperatureUnit::Fahrenheit),
            now,
            Some(&colors),
            AppearanceSettings::default(),
            Sidebar::default(),
            false,
            &Selections::new(),
            &Menus::default(),
            &Mappings::default(),
            None,
        )
        .to_html();
        assert!(html.contains("Family Event"));
        assert!(html.contains("--event-color:#aa4455"));
        assert!(html.contains(r#"http-equiv="refresh" content="23""#));
        assert!(html.contains("Sample weather"));
        assert!(!html.contains("Google color preview"));
    }

    #[test]
    fn white_mode_keeps_the_wall_calendar_light_when_night_is_selected() {
        let now = Local.with_ymd_and_hms(2026, 11, 24, 23, 0, 0).unwrap();
        let location = "0,0".parse().ok();
        let html = page_at_with_colors(
            &[],
            (&WeatherSnapshot::Fixture, TemperatureUnit::Fahrenheit),
            now,
            None,
            AppearanceSettings {
                background: crate::appearance::Background::None,
                lighting: crate::appearance::Lighting::Night,
                location,
                ..AppearanceSettings::default()
            },
            Sidebar::default(),
            false,
            &Selections::new(),
            &Menus::default(),
            &Mappings::default(),
            None,
        )
        .to_html();
        assert!(html.contains(r#"data-background="none" data-season="autumn" data-light="day""#));
        assert_eq!(html.matches(r#"class="week""#).count(), 4);
        assert!(html.contains("Sample weather"));
    }
}
