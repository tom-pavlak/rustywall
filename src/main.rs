mod app;
mod appearance;
mod calendar;
mod chores;
mod config_file;
mod countdown;
mod display_names;
mod feed;
mod google;
#[cfg(feature = "google-validation")]
mod google_validation;
mod household;
mod ics;
mod location;
mod meals;
mod refresh;
mod remote;
mod rewards;
mod settings;
mod weather;

use std::{net::Ipv4Addr, sync::Arc};

use axum::{
    Form, Json, Router,
    extract::{Path, Query, Request, State},
    http::{
        HeaderMap, StatusCode,
        header::{CACHE_CONTROL, CONTENT_TYPE, ORIGIN, X_FRAME_OPTIONS},
    },
    middleware::{self, Next},
    response::{Html, IntoResponse, Redirect, Response},
    routing::get,
};
use chrono::Local;
use leptos::prelude::RenderHtml;
use serde::Deserialize;
use tokio::{
    net::TcpListener,
    sync::{Mutex, watch},
};

#[derive(Clone)]
struct DisplayState {
    runtime: Arc<Mutex<Runtime>>,
    #[cfg(feature = "google-validation")]
    google_colors: Option<(feed::SourceId, google_validation::SessionColors)>,
}

struct Runtime {
    store: settings::Store,
    navigation: remote::Navigation,
    parent: household::Sessions,
    config: settings::Config,
    calendars: feed::Calendars,
    meals_directory: std::path::PathBuf,
    google_sign_in: google::setup::SignIn,
    weather: watch::Receiver<weather::Snapshot>,
}

impl Runtime {
    fn new(store: settings::Store, meals_directory: std::path::PathBuf) -> Self {
        let config = store.config();
        let mut calendars = feed::Calendars::default();
        calendars.configure(&config, false, &meals_directory);
        let weather = weather::start(&config.weather, None);
        Self {
            store,
            navigation: remote::Navigation::default(),
            parent: household::Sessions::default(),
            config,
            calendars,
            meals_directory,
            google_sign_in: google::setup::SignIn::default(),
            weather,
        }
    }

    fn apply(&mut self, store: settings::Store) {
        let config = store.config();
        let replace_google = config.google.auth_changed(&self.config.google);
        if self.config.ics != config.ics
            || self.config.google != config.google
            || self.config.meals.sources != config.meals.sources
        {
            self.calendars
                .configure(&config, replace_google, &self.meals_directory);
        } else if self.config.countdowns != config.countdowns {
            self.calendars.update_countdowns(&config.countdowns);
        }
        if replace_google {
            self.google_sign_in = google::setup::SignIn::default();
        }
        let same_provider = self.config.weather.provider == config.weather.provider;
        let same_location = self.config.weather.location == config.weather.location;
        if !same_provider
            || !same_location
            || self.config.weather.mode != config.weather.mode
            || self.config.weather.user_agent != config.weather.user_agent
        {
            let cache = (same_provider && same_location).then(|| self.weather.borrow().clone());
            self.weather = weather::start(&config.weather, cache);
        }
        if self.config.display_mode != config.display_mode {
            self.navigation = remote::Navigation::default();
        }
        self.store = store;
        self.config = config;
    }

    fn display_snapshot(&self, today: chrono::NaiveDate) -> remote::Snapshot {
        let mut snapshot =
            self.navigation
                .snapshot(self.config.display_mode, today, tokio::time::Instant::now());
        let chores = &self.store.chores.data;
        let modules = self.config.sidebar.modules(self.config.display_mode);
        snapshot.household = chores.enabled.then(|| remote::HouseholdStatus {
            version: chores.tag(today),
            sidebar: (modules.chores && chores.available())
                || (modules.rewards && chores.has_reward_goals()),
            rewards: chores.rewards_enabled(),
        });
        snapshot
    }

    async fn save_chores(
        &mut self,
        mut store: chores::Store,
    ) -> Result<(), (StatusCode, &'static str)> {
        let (store, directory_sync) = tokio::task::spawn_blocking(move || {
            let directory = store.persist()?;
            Ok::<_, std::io::Error>((store, directory.sync_all()))
        })
        .await
        .map_err(|_| save_failure())?
        .map_err(|error| {
            eprintln!("RustyWall: could not save household data ({error}).");
            save_failure()
        })?;
        if self.store.chores.data.parent_pin != store.data.parent_pin || !store.data.enabled {
            self.parent = household::Sessions::default();
        }
        self.store.chores = Arc::new(store);
        directory_sync.map_err(|error| {
            eprintln!("RustyWall: household data replaced but directory sync failed ({error}).");
            save_failure()
        })
    }

    async fn save(&mut self, change: settings::Change) -> Result<(), (StatusCode, &'static str)> {
        let mut store = self.store.clone();
        let (store, result) = tokio::task::spawn_blocking(move || {
            let result = store.save(change);
            (store, result)
        })
        .await
        .map_err(|error| {
            eprintln!("RustyWall: settings task failed ({error}).");
            save_failure()
        })?;
        self.apply(store);
        result.map_err(|error| {
            eprintln!("RustyWall: could not save settings ({error}).");
            save_failure()
        })
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::io::Result<()> {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--licenses")
    {
        print!(
            "{}\nBundled Lato fonts\n\n{}",
            include_str!("../LICENSE"),
            include_str!("../assets/fonts/lato/OFL.txt"),
        );
        let notices = include_str!(concat!(env!("OUT_DIR"), "/third-party-notices.txt"));
        if !notices.is_empty() {
            print!("\n{notices}");
        }
        return Ok(());
    }

    let store = settings::Store::from_env().map_err(|error| {
        std::io::Error::new(
            error.kind(),
            format!("Could not read RustyWall settings ({error})"),
        )
    })?;
    #[cfg(feature = "google-validation")]
    let try_google_colors = match std::env::args().nth(1).as_deref() {
        None => false,
        Some("--try-google-colors") => true,
        Some(option @ ("--validate-google" | "--preview-google-colors")) => {
            return google_validation::run(option == "--preview-google-colors", &store.config())
                .await
                .map_err(std::io::Error::other);
        }
        Some(_) => {
            return Err(std::io::Error::other(
                "Expected --validate-google, --preview-google-colors, or --try-google-colors.",
            ));
        }
    };

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 3030)).await?;
    let runtime = Runtime::new(store, meals::directory());
    #[cfg(feature = "google-validation")]
    let google_colors = if try_google_colors {
        runtime
            .calendars
            .snapshots(&runtime.config)
            .into_iter()
            .find(|source| matches!(source.id, feed::SourceId::Ics(_)))
            .map(|source| {
                (
                    source.id,
                    google_validation::start_session(runtime.config.clone()),
                )
            })
    } else {
        None
    };
    let app = router(DisplayState {
        runtime: Arc::new(Mutex::new(runtime)),
        #[cfg(feature = "google-validation")]
        google_colors,
    });

    let address = listener.local_addr()?;
    println!("RustyWall is listening at http://{address}");
    println!("Settings are at http://{address}/settings");
    println!("The remote is at http://{address}/remote");
    println!("Tablet mode is at http://{address}/tablet");
    axum::serve(listener, app).await
}

fn router(state: DisplayState) -> Router {
    with_static_assets(Router::new())
        .route("/", get(home))
        .route("/tablet", get(tablet))
        .route("/tablet/", get(tablet))
        .route("/tablet/household", get(tablet_household))
        .route("/settings", get(settings))
        .route(
            "/settings/chores",
            axum::routing::post(save_household_settings)
                .layer(axum::extract::DefaultBodyLimit::max(2048))
                .layer(axum::middleware::from_fn(remote::protect)),
        )
        .route(
            "/settings/google/connect",
            axum::routing::post(google::setup::connect),
        )
        .route(google::oauth::CALLBACK_PATH, get(google::setup::callback))
        .route(
            "/settings/configuration",
            axum::routing::post(save_settings),
        )
        .route("/settings/countdowns", axum::routing::post(set_countdown))
        .route_layer(middleware::from_fn(require_display_host))
        .merge(remote::routes())
        .with_state(state)
}

async fn require_display_host(request: Request, next: Next) -> Response {
    if remote::allowed_origin(request.headers()).is_none() {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut response = next.run(request).await;
    response.headers_mut().insert(
        X_FRAME_OPTIONS,
        axum::http::HeaderValue::from_static("DENY"),
    );
    response
}

fn with_static_assets<S: Clone + Send + Sync + 'static>(router: Router<S>) -> Router<S> {
    router
        .route("/style.css", get(stylesheet))
        .route("/settings/style.css", get(settings_stylesheet))
        .route("/display.js", get(display_script))
        .route(
            "/tablet/style.css",
            get(|| async {
                (
                    [(CONTENT_TYPE, "text/css; charset=utf-8")],
                    include_str!("../style/tablet.css"),
                )
            }),
        )
        .route(
            "/tablet/app.js",
            get(|| async {
                (
                    [(CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    app::tablet::SCRIPT,
                )
            }),
        )
        .route("/fonts/lato/{face}", get(lato_font))
        .route("/scenery/{season}", get(scenery))
        .route("/favicon.ico", get(|| async { brand_file("favicon.ico") }))
        .route(
            "/brand/{name}",
            get(|Path(name): Path<String>| async move { brand_file(&name) }),
        )
}

async fn home(State(state): State<DisplayState>) -> impl IntoResponse {
    render_display(state, None).await
}

async fn tablet(
    State(state): State<DisplayState>,
    Query(navigation): Query<app::tablet::Navigation>,
) -> impl IntoResponse {
    render_display(state, Some(navigation)).await
}

#[derive(serde::Serialize)]
struct TabletHousehold {
    chores: chores::View,
    rewards: Option<rewards::View>,
}

async fn tablet_household(State(state): State<DisplayState>) -> Response {
    let runtime = state.runtime.lock().await;
    let household = &runtime.store.chores.data;
    let today = Local::now().date_naive();
    let Some(chores) = household.view(today) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let snapshot = TabletHousehold {
        chores,
        rewards: household.rewards_view(today),
    };
    drop(runtime);
    ([(CACHE_CONTROL, "no-store")], Json(snapshot)).into_response()
}

async fn render_display(
    state: DisplayState,
    tablet: Option<app::tablet::Navigation>,
) -> impl IntoResponse {
    let now = Local::now();
    let (
        sources,
        weather,
        appearance,
        anchor,
        temperature_unit,
        sidebar,
        wrap_event_titles,
        schools,
        meal_sources,
        display_names,
        legend_entries,
        selections,
        chores,
    ) = {
        let runtime = state.runtime.lock().await;
        (
            runtime.calendars.snapshots(&runtime.config),
            runtime.weather.borrow().clone(),
            runtime.config.appearance(),
            tablet
                .is_none()
                .then(|| runtime.display_snapshot(now.date_naive()).anchor),
            runtime.config.weather.temperature_unit,
            runtime.config.sidebar,
            runtime.config.wrap_event_titles,
            runtime.config.meals.schools.clone(),
            runtime.calendars.meal_sources(&runtime.config),
            runtime.config.display_names.clone(),
            (runtime.config.legend_mode == settings::LegendMode::Custom)
                .then(|| runtime.config.legend_entries.clone()),
            runtime.config.countdowns.clone(),
            runtime.store.chores.clone(),
        )
    };
    #[cfg(feature = "google-validation")]
    let colors = state.google_colors.and_then(|(id, colors)| {
        let source = sources.first().filter(|source| source.id == id)?;
        colors.for_calendar(&source.snapshot)
    });
    #[cfg(not(feature = "google-validation"))]
    let colors: Option<app::DayColors> = None;
    let menus = meals::Menus {
        schools: &schools,
        calendars: &sources,
        feeds: &meal_sources,
    };
    let display = app::DisplayData {
        sources: &sources,
        forecast: (&weather, temperature_unit),
        appearance,
        sidebar,
        wrap_event_titles,
        selections: &selections,
        colors: colors.as_ref(),
        meals: &menus,
        names: &display_names,
        custom_legend: legend_entries.as_deref(),
        household: &chores.data,
    };
    let html = match tablet {
        Some(navigation) => app::tablet::page(display, now, navigation).to_html(),
        None => app::page(display, now, anchor.unwrap_or_else(|| now.date_naive())).to_html(),
    };
    ([(CACHE_CONTROL, "no-store")], Html(html))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SettingsQuery {
    q: String,
    page: usize,
    browse: bool,
    countdowns: bool,
    google_calendars: bool,
    google_error: Option<google::oauth::Error>,
    saved: Option<settings::Section>,
    open: Option<String>,
}

async fn settings(
    State(state): State<DisplayState>,
    Query(query): Query<SettingsQuery>,
    Query(names): Query<app::display_names::Browse>,
) -> impl IntoResponse {
    let feedback = query
        .google_error
        .map(|error| app::settings::Feedback {
            section: settings::Section::Google,
            message: error.message(),
            error: true,
        })
        .or_else(|| {
            query.saved.map(|section| app::settings::Feedback {
                section,
                message: "Settings saved.",
                error: false,
            })
        });
    render_settings(&state, query, names, feedback).await
}

async fn render_settings(
    state: &DisplayState,
    query: SettingsQuery,
    names: app::display_names::Browse,
    feedback: Option<app::settings::Feedback>,
) -> impl IntoResponse + use<> {
    let (config, sources, forecast, google, meals, chores) = {
        let runtime = state.runtime.lock().await;
        (
            runtime.config.clone(),
            runtime.calendars.snapshots(&runtime.config),
            runtime.weather.borrow().clone(),
            runtime.calendars.google(),
            runtime.calendars.meal_sources(&runtime.config),
            runtime.store.chores.clone(),
        )
    };
    let google_calendars = if query.google_calendars {
        Some(match google {
            Some(client) => client
                .calendars()
                .await
                .map(|mut calendars| {
                    calendars.retain(|calendar| calendar.readable());
                    calendars
                        .sort_by(|a, b| a.summary.cmp(&b.summary).then_with(|| a.id.cmp(&b.id)));
                    calendars
                })
                .map_err(|error| error.to_string()),
            None => Err("Connect Google to see your calendars.".into()),
        })
    } else {
        None
    };
    let browse = query.browse || query.page > 0 || !query.q.trim().is_empty();
    let html = app::settings::page(
        &config,
        &chores.data,
        &sources,
        &meals,
        &forecast,
        google_calendars.as_ref(),
        &config.countdowns,
        Local::now(),
        app::settings::CountdownSearch {
            query: query.q.chars().take(200).collect(),
            page: query.page,
            open: browse || query.countdowns,
        },
        names,
        feedback,
        query.open.as_deref(),
    )
    .to_html();
    ([(CACHE_CONTROL, "no-store")], Html(html))
}

async fn save_settings(
    State(state): State<DisplayState>,
    headers: HeaderMap,
    Query(names): Query<app::display_names::Browse>,
    Form(form): Form<settings::Form>,
) -> Response {
    if !same_origin(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }

    let section = form.section;
    let redirect = if section == settings::Section::DisplayNames {
        names.saved_url()
    } else if section == settings::Section::Google && form.google_picker.is_some() {
        "/settings?saved=google&google_calendars=true#google-calendars".to_owned()
    } else {
        section.saved_url().to_owned()
    };
    let settings_state = state.clone();
    // Finish applying an accepted save even if the client closes the page.
    let result = tokio::spawn(async move {
        let current_weather = settings_state.runtime.lock().await.config.weather.clone();
        let change = form
            .change(&current_weather)
            .await
            .map_err(|message| (StatusCode::UNPROCESSABLE_ENTITY, message))?;
        let mut runtime = settings_state.runtime.lock().await;
        if let settings::Change::Meals(meals::Edit::Add(school) | meals::Edit::Update(school)) =
            &change
        {
            runtime
                .config
                .validate_meal_sources(school)
                .map_err(|message| (StatusCode::UNPROCESSABLE_ENTITY, message))?;
        }
        runtime.save(change).await
    })
    .await;
    let (status, message) = match result {
        Ok(Ok(())) => return Redirect::to(&redirect).into_response(),
        Ok(Err(error)) => error,
        Err(error) => {
            eprintln!("RustyWall: settings update failed ({error}).");
            save_failure()
        }
    };
    let feedback = app::settings::Feedback {
        section,
        error: true,
        message,
    };
    (
        status,
        render_settings(&state, SettingsQuery::default(), names, Some(feedback)).await,
    )
        .into_response()
}

async fn save_household_settings(
    State(state): State<DisplayState>,
    Form(form): Form<household::SettingsForm>,
) -> Response {
    let result = household::save_settings(state.clone(), form).await;
    let section = settings::Section::Household;
    let (status, message) = match result {
        Ok(()) => return Redirect::to(section.saved_url()).into_response(),
        Err(error) => error,
    };
    (
        status,
        render_settings(
            &state,
            SettingsQuery::default(),
            Default::default(),
            Some(app::settings::Feedback {
                section,
                message,
                error: true,
            }),
        )
        .await,
    )
        .into_response()
}

fn save_failure() -> (StatusCode, &'static str) {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "Could not save settings.",
    )
}

fn same_origin(headers: &HeaderMap) -> bool {
    let Some((scheme, host)) = remote::allowed_origin(headers) else {
        return false;
    };
    let cross_origin = headers
        .get("sec-fetch-site")
        .is_some_and(|site| site != "same-origin" && site != "none");
    !cross_origin
        && headers
            .get(ORIGIN)
            .is_none_or(|origin| remote::matches_origin(origin, scheme, &host))
}

#[derive(Deserialize)]
struct CountdownForm {
    action: CountdownAction,
    selection: String,
    #[serde(flatten)]
    presentation: CountdownAppearanceForm,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct CountdownAppearanceForm {
    display_name: String,
    emoji: String,
    order: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum CountdownAction {
    Add,
    Remove,
    Edit,
}

async fn set_countdown(
    State(state): State<DisplayState>,
    headers: HeaderMap,
    Form(form): Form<CountdownForm>,
) -> Response {
    if !same_origin(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Ok(selection) = serde_json::from_str::<countdown::Selection>(&form.selection) else {
        return countdown_error(
            &state,
            StatusCode::BAD_REQUEST,
            "Invalid countdown reference.",
        )
        .await;
    };
    let add = matches!(form.action, CountdownAction::Add);
    let presentation = if matches!(form.action, CountdownAction::Edit) {
        let fields = form.presentation;
        match countdown::Presentation::parse(&fields.display_name, &fields.emoji, &fields.order) {
            Ok(presentation) => Some(presentation),
            Err(message) => {
                return countdown_error(&state, StatusCode::BAD_REQUEST, message).await;
            }
        }
    } else {
        None
    };
    let runtime = state.runtime.clone();
    let result = tokio::spawn(async move {
        let mut runtime = runtime.lock().await;
        let mut selections = runtime.config.countdowns.clone();
        if add {
            let now = Local::now();
            let available = !(selection.every_occurrence && selection.event.occurrence.is_some())
                && runtime
                    .calendars
                    .snapshots(&runtime.config)
                    .iter()
                    .any(|source| countdown::resolve(&selection, source, &now).is_some());
            if !available {
                return Err((StatusCode::CONFLICT, "This event is no longer available."));
            }
            selections.entry(selection).or_default();
        } else if let Some(presentation) = presentation {
            let Some(current) = selections.get_mut(&selection) else {
                return Err((StatusCode::CONFLICT, "This countdown has been removed."));
            };
            *current = presentation;
        } else {
            selections.remove(&selection);
        }
        if selections != runtime.config.countdowns {
            runtime
                .save(settings::Change::Countdowns(selections))
                .await?;
        }
        Ok(())
    })
    .await;
    let (status, message) = match result {
        Ok(Ok(())) => {
            return Redirect::to(settings::Section::Countdowns.saved_url()).into_response();
        }
        Ok(Err(error)) => error,
        Err(error) => {
            eprintln!("RustyWall: countdown update failed ({error}).");
            save_failure()
        }
    };
    countdown_error(&state, status, message).await
}

async fn countdown_error(
    state: &DisplayState,
    status: StatusCode,
    message: &'static str,
) -> Response {
    let feedback = app::settings::Feedback {
        section: settings::Section::Countdowns,
        message,
        error: true,
    };
    (
        status,
        render_settings(
            state,
            SettingsQuery::default(),
            Default::default(),
            Some(feedback),
        )
        .await,
    )
        .into_response()
}

async fn stylesheet() -> ([(axum::http::HeaderName, &'static str); 1], &'static str) {
    (
        [(CONTENT_TYPE, "text/css; charset=utf-8")],
        concat!(
            include_str!("../style/chores.css"),
            include_str!("../style/main.css")
        ),
    )
}

async fn settings_stylesheet() -> ([(axum::http::HeaderName, &'static str); 1], &'static str) {
    (
        [(CONTENT_TYPE, "text/css; charset=utf-8")],
        concat!(
            include_str!("../style/interface.css"),
            include_str!("../style/settings.css")
        ),
    )
}

async fn display_script() -> ([(axum::http::HeaderName, &'static str); 1], &'static str) {
    (
        [(CONTENT_TYPE, "text/javascript; charset=utf-8")],
        app::DISPLAY_SCRIPT,
    )
}

fn brand_file(name: &str) -> Response {
    let (content_type, bytes): (&str, &[u8]) = match name {
        "favicon.ico" => (
            "image/vnd.microsoft.icon",
            include_bytes!("../assets/brand/favicon.ico"),
        ),
        "favicon.svg" => (
            "image/svg+xml",
            include_bytes!("../assets/brand/favicon.svg"),
        ),
        "settings.svg" => (
            "image/svg+xml",
            include_bytes!("../assets/brand/settings.svg"),
        ),
        "calendar-192.png" => (
            "image/png",
            include_bytes!("../assets/brand/calendar-192.png"),
        ),
        "calendar-512.png" => (
            "image/png",
            include_bytes!("../assets/brand/calendar-512.png"),
        ),
        "settings-192.png" => (
            "image/png",
            include_bytes!("../assets/brand/settings-192.png"),
        ),
        "settings-512.png" => (
            "image/png",
            include_bytes!("../assets/brand/settings-512.png"),
        ),
        "calendar.webmanifest" => (
            "application/manifest+json",
            include_bytes!("../assets/brand/calendar.webmanifest"),
        ),
        "settings.webmanifest" => (
            "application/manifest+json",
            include_bytes!("../assets/brand/settings.webmanifest"),
        ),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    ([(CONTENT_TYPE, content_type)], bytes).into_response()
}

async fn lato_font(Path(face): Path<String>) -> impl IntoResponse {
    let (content_type, font): (&'static str, &'static [u8]) = match face.as_str() {
        "Lato-Light.ttf" => (
            "font/ttf",
            include_bytes!("../assets/fonts/lato/Lato-Light.ttf"),
        ),
        "Lato-Regular.woff2" => (
            "font/woff2",
            include_bytes!("../assets/fonts/lato/Lato-Regular.woff2"),
        ),
        "Lato-Medium.woff2" => (
            "font/woff2",
            include_bytes!("../assets/fonts/lato/Lato-Medium.woff2"),
        ),
        "Lato-SemiBold.woff2" => (
            "font/woff2",
            include_bytes!("../assets/fonts/lato/Lato-SemiBold.woff2"),
        ),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    (
        [
            (CONTENT_TYPE, content_type),
            (CACHE_CONTROL, "public, max-age=86400"),
        ],
        font,
    )
        .into_response()
}

async fn scenery(Path(season): Path<String>) -> impl IntoResponse {
    // Older display tabs may still request the original URLs.
    let image: &'static [u8] = match season.as_str() {
        "spring-illustrated.webp" | "spring.jpg" => {
            include_bytes!("../assets/scenery/spring-illustrated.webp")
        }
        "summer-illustrated.webp" | "summer.jpg" => {
            include_bytes!("../assets/scenery/summer-illustrated.webp")
        }
        "autumn-illustrated.webp" | "autumn.jpg" => {
            include_bytes!("../assets/scenery/autumn-illustrated.webp")
        }
        "winter-illustrated.webp" | "winter.jpg" => {
            include_bytes!("../assets/scenery/winter-illustrated.webp")
        }
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    (
        [
            (CONTENT_TYPE, "image/webp"),
            (CACHE_CONTROL, "public, max-age=86400"),
        ],
        image,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use axum::{
        body::{Body, to_bytes},
        http::{
            Request,
            header::{HOST, LOCATION},
        },
    };
    use chrono::Days;
    use tower::ServiceExt;

    use super::*;

    async fn request(app: &Router, path: &str, form: Option<&str>) -> Response {
        let mut request = Request::builder().uri(path).header(HOST, "127.0.0.1:3030");
        let body = match form {
            Some(fields) => {
                request = request
                    .method("POST")
                    .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .header("sec-fetch-site", "same-origin");
                Body::from(fields.to_owned())
            }
            None => Body::empty(),
        };
        app.clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap()
    }

    async fn html(response: Response) -> String {
        let body = to_bytes(response.into_body(), 262_144).await.unwrap();
        String::from_utf8(body.to_vec()).unwrap()
    }

    fn save_display_names(source: &feed::SourceId, edits: &[(&str, Option<&str>, &str)]) -> String {
        let reference = serde_json::to_string(&display_names::CalendarReference {
            source: source.clone(),
            calendar: "Test calendar".into(),
        })
        .unwrap();
        let mut url = reqwest::Url::parse("https://localhost/settings/configuration").unwrap();
        let mut fields = url.query_pairs_mut();
        fields
            .append_pair("section", "displaynames")
            .append_pair("name_calendar", &reference);
        for (original, saved, name) in edits {
            fields.append_pair(&display_names::input_name(original, *saved), name);
        }
        drop(fields);
        url.query().unwrap().to_owned()
    }

    #[tokio::test]
    async fn sticky_display_names_apply_by_exact_title_and_survive_absence_and_restarts() {
        const ORIGINAL: &str = "Practice: Squad & friends";
        const VARIANT: &str = "practice: Squad & friends";
        const SECOND_TITLE: &str = "Squad's game\nCourt two";
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings.json");
        let source = feed::SourceId::Ics("first".into());
        let other = feed::SourceId::Ics("second".into());
        let today = Local::now().date_naive();
        let tomorrow = today + Days::new(1);
        let connect = |id: &feed::SourceId, events: &[(&str, &str, chrono::NaiveDate)]| {
            let mut data = calendar::CalendarData::default();
            for (uid, title, day) in events {
                data.add(
                    calendar::Occurrence {
                        untitled: false,
                        id: Some(calendar::EventId {
                            uid: (*uid).into(),
                            occurrence: None,
                        }),
                        title: (*title).into(),
                        start: calendar::Stamp::Date(*day),
                        end: None,
                        color: None,
                    },
                    today,
                    tomorrow + Days::new(1),
                );
            }
            feed::Source {
                id: id.clone(),
                label: Some(if id == &source { "Family" } else { "School" }.into()),
                fallback_name: None,
                custom_color: None,
                snapshot: feed::Snapshot::loaded(Arc::new(data)),
            }
        };
        let open = |events: &[(&str, &str, chrono::NaiveDate)]| {
            let store = settings::Store::open(
                settings.clone(),
                settings::Config {
                    sidebar: settings::Sidebar {
                        calendar: settings::SidebarModules {
                            today: true,
                            upcoming: true,
                            ..Default::default()
                        },
                        ..settings::Sidebar::default()
                    },
                    ..settings::Config::default()
                },
            )
            .unwrap();
            let mut runtime = Runtime::new(store, meals::directory());
            runtime.calendars = feed::Calendars::fixtures([
                connect(&source, events),
                connect(&other, &[("unrelated", ORIGINAL, today)]),
            ]);
            router(DisplayState {
                runtime: Arc::new(Mutex::new(runtime)),
                #[cfg(feature = "google-validation")]
                google_colors: None,
            })
        };
        let selection = countdown::Selection::new(
            &source,
            calendar::EventId {
                uid: "future".into(),
                occurrence: None,
            },
            false,
        );
        settings::Store::open(settings.clone(), settings::Config::default())
            .unwrap()
            .save(settings::Change::Countdowns(countdown::Selections::from([
                (selection.clone(), countdown::Presentation::default()),
            ])))
            .unwrap();

        let app = open(&[
            ("today", ORIGINAL, today),
            ("future", ORIGINAL, tomorrow),
            ("game", SECOND_TITLE, tomorrow),
        ]);
        let before = html(request(&app, "/", None).await).await;
        assert!(before.contains("Practice: Squad &amp; friends"));
        let names_page = html(request(&app, "/settings?name_q=Squad", None).await).await;
        let names_section = names_page
            .split_once(r#"id="display-names""#)
            .unwrap()
            .1
            .split_once("</details>")
            .unwrap()
            .0;
        assert_eq!(
            names_section
                .matches(r#"placeholder="Original title""#)
                .count(),
            2
        );
        assert!(
            names_section.contains("Save display names") && !names_section.contains("<details")
        );

        let endpoint = "/settings/configuration?name_q=Squad";
        let invalid = request(
            &app,
            endpoint,
            Some(&save_display_names(
                &source,
                &[
                    (ORIGINAL, None, "Basketball 🏀"),
                    (SECOND_TITLE, None, "Game\nDay"),
                ],
            )),
        )
        .await;
        assert_eq!(invalid.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(
            !html(request(&app, "/", None).await)
                .await
                .contains("Basketball 🏀")
        );

        let response = request(
            &app,
            endpoint,
            Some(&save_display_names(
                &source,
                &[
                    (ORIGINAL, None, "Basketball 🏀"),
                    (SECOND_TITLE, None, "Game"),
                ],
            )),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert!(
            response.headers()[LOCATION]
                .to_str()
                .unwrap()
                .contains("name_q=Squad")
        );
        let wall = html(request(&app, "/", None).await).await;
        assert!(wall.contains(r#"class="event-title">Game</span>"#));
        assert_eq!(
            wall.matches(r#"class="event-title">Basketball 🏀"#).count(),
            2
        );
        assert_eq!(
            wall.matches(r#"class="agenda-title">Basketball 🏀"#)
                .count(),
            2
        );
        assert!(wall.contains(r#">Basketball 🏀</span>"#));
        let header = wall.split_once("</header>").unwrap().0;
        assert!(header.contains("Basketball 🏀"));
        assert!(wall.contains(r#"class="event-title">Practice: Squad &amp; friends"#));
        let response = request(
            &app,
            "/settings/countdowns",
            Some(&countdown_form(
                "edit",
                &selection,
                &[("display_name", "Game day")],
            )),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let wall = html(request(&app, "/", None).await).await;
        assert!(wall.split_once("</header>").unwrap().0.contains("Game day"));
        let tablet = html(request(&app, "/tablet", None).await).await;
        assert!(
            tablet
                .split_once("</header>")
                .unwrap()
                .0
                .contains("Game day")
        );
        assert!(tablet.contains("Basketball 🏀"));
        drop(app);

        let app = open(&[("case-variant", VARIANT, today)]);
        let review = html(request(&app, "/settings", None).await).await;
        assert!(review.contains("Save display names"));
        assert!(review.contains("Restore original title"));
        assert!(review.contains("Basketball 🏀"));
        let response = request(
            &app,
            endpoint,
            Some(&save_display_names(
                &source,
                &[
                    (ORIGINAL, Some("Basketball 🏀"), "Basketball practice"),
                    (SECOND_TITLE, None, ""),
                ],
            )),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        drop(app);

        let app = open(&[
            ("new-event", ORIGINAL, tomorrow),
            ("case-variant", VARIANT, today),
            ("new-game", SECOND_TITLE, tomorrow),
        ]);
        let wall = html(request(&app, "/", None).await).await;
        assert_eq!(
            wall.matches(r#"class="event-title">Basketball practice"#)
                .count(),
            1
        );
        assert!(wall.contains(r#"class="event-title">practice: Squad &amp; friends"#));
        assert!(wall.contains(r#"class="event-title">Game</span>"#));
        let response = request(
            &app,
            endpoint,
            Some(&save_display_names(
                &source,
                &[
                    (ORIGINAL, Some("Basketball practice"), ""),
                    (SECOND_TITLE, Some("Game"), ""),
                ],
            )),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let wall = html(request(&app, "/", None).await).await;
        assert!(!wall.contains("Basketball practice"));
        assert_eq!(
            wall.matches(r#"class="event-title">Practice: Squad &amp; friends"#)
                .count(),
            2
        );
        assert!(
            settings::Store::open(settings, settings::Config::default())
                .unwrap()
                .config()
                .display_names
                .is_empty()
        );
    }

    #[tokio::test]
    async fn legacy_menus_migrate_and_multiple_schools_keep_their_shared_sources() {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings.json");
        let meals_directory = dir.path().join("meals");
        std::fs::create_dir(&meals_directory).unwrap();
        let breakfast = meals::Source::parse("breakfast.ics").unwrap().id();
        let lunch = meals::Source::parse("lunch.ics").unwrap().id();
        let middle = meals::Source::parse("middle.ics").unwrap().id();
        let file = serde_json::json!({
            "meals": { "breakfast": { "local": "breakfast.ics" }, "lunch": { "local": "lunch.ics" } },
            "display_names": [{ "source": lunch, "calendar": "Lunch", "titles": { "Lunch source text": "Lunch alias" } }]
        });
        std::fs::write(&settings, serde_json::to_vec(&file).unwrap()).unwrap();

        let today = Local::now().date_naive();
        let date = meals::school_days(calendar::week_start(today))[0];
        let earlier = date - Days::new(7);
        let later = meals::school_days(today + Days::new(7))[0];
        let event = |uid, date: chrono::NaiveDate, title| {
            format!(
                "BEGIN:VEVENT\r\nUID:{uid}\r\nDTSTART;VALUE=DATE:{}\r\nSUMMARY:{title}\r\nEND:VEVENT\r\n",
                date.format("%Y%m%d")
            )
        };
        for (file, title) in [
            ("breakfast.ics", "Breakfast source text"),
            ("lunch.ics", "Lunch source text"),
            ("middle.ics", "Middle source text"),
        ] {
            let mut events = event("menu", date, title);
            if file == "lunch.ics" {
                events.push_str(&event("earlier", earlier, "Earlier lunch"));
                events.push_str(&event("later", later, "Later lunch"));
            }
            std::fs::write(
                meals_directory.join(file),
                format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{events}END:VCALENDAR\r\n"),
            )
            .unwrap();
        }
        let config = || {
            settings::Store::open(settings.clone(), settings::Config::default())
                .unwrap()
                .config()
        };
        let open = || {
            let store =
                settings::Store::open(settings.clone(), settings::Config::default()).unwrap();
            router(DisplayState {
                runtime: Arc::new(Mutex::new(Runtime::new(store, meals_directory.clone()))),
                #[cfg(feature = "google-validation")]
                google_colors: None,
            })
        };
        async fn submit(app: &Router, fields: &[(&str, &str)]) -> Response {
            let mut url = reqwest::Url::parse("https://localhost/settings/configuration").unwrap();
            url.query_pairs_mut()
                .append_pair("section", "meals")
                .extend_pairs(fields.iter().copied());
            request(app, "/settings/configuration", url.query()).await
        }
        async fn save(app: &Router, fields: &[(&str, &str)]) {
            let response = submit(app, fields).await;
            assert_eq!(response.status(), StatusCode::SEE_OTHER);
            assert_eq!(
                response.headers()[LOCATION],
                "/settings?saved=meals#school-meals"
            );
        }
        async fn wall_with(app: &Router, titles: &[&str]) -> String {
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                loop {
                    let wall = html(request(app, "/", None).await).await;
                    if titles.iter().all(|title| wall.contains(title)) {
                        return wall;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("meal sources finished loading")
        }

        let migrated = config();
        let [school] = migrated.meals.schools.as_slice() else {
            panic!("expected one migrated school")
        };
        assert!(school.enabled && school.name.is_empty());
        assert_eq!(school.breakfast.as_ref(), Some(&breakfast));
        assert_eq!(school.lunch.as_ref(), Some(&lunch));
        let legacy_id = school.id.clone();
        let breakfast_value = serde_json::to_string(&breakfast).unwrap();
        let lunch_value = serde_json::to_string(&lunch).unwrap();
        let middle_value = serde_json::to_string(&middle).unwrap();

        let app = open();
        let single = wall_with(&app, &["Breakfast source text", "Lunch alias"]).await;
        let (_, layout) = single
            .split_once(r#"<div class="calendar-layout">"#)
            .unwrap();
        let (layout, _) = layout.split_once("</footer></div>").unwrap();
        assert!(layout.contains(r#"class="calendar-viewport""#));
        assert!(layout.contains(r#"class="school-meals""#));
        let (calendar, footer) = single.split_once("<footer").unwrap();
        assert!(!calendar.contains("Breakfast source text") && !calendar.contains("Lunch alias"));
        assert!(!footer.contains("Lunch source text"));
        assert!(!footer.contains("school-meals-multiple"));
        assert!(!footer.contains("<h2>"));
        assert_eq!(footer.matches("<time ").count(), 5);
        assert_eq!(footer.matches(r#"data-meal="breakfast""#).count(), 1);
        assert_eq!(footer.matches(r#"data-meal="lunch""#).count(), 1);
        assert_eq!(footer.matches(r#"class="school-menu-day""#).count(), 5);

        remote_snapshot(&app, Some("previous")).await;
        let wall = html(request(&app, "/", None).await).await;
        let (_, footer) = wall.split_once("<footer").unwrap();
        assert!(footer.contains("Earlier lunch"));
        assert!(footer.contains(&earlier.format("%A · %b %-d").to_string()));
        assert!(!footer.contains("Lunch alias"));

        remote_snapshot(&app, Some("today")).await;
        let wall = html(request(&app, "/", None).await).await;
        let (_, footer) = wall.split_once("<footer").unwrap();
        assert!(footer.contains("Lunch alias"));
        assert!(!footer.contains("Earlier lunch"));

        remote_snapshot(&app, Some("agenda")).await;
        remote_snapshot(&app, Some("next")).await;
        let wall = html(request(&app, "/", None).await).await;
        assert!(!wall.contains("<footer"));
        let card = wall
            .split(r#"<section class="weekly-agenda-card"#)
            .find(|card| card.contains("Later lunch"))
            .unwrap();
        assert!(card.contains(&format!(r#"datetime="{later}""#)));
        assert!(card.contains(r#"class="weekly-agenda-meals""#));
        assert!(!wall.contains("Lunch alias"));
        remote_snapshot(&app, Some("calendar")).await;

        save(
            &app,
            &[
                ("meal_action", "save"),
                ("school_id", &legacy_id),
                ("school_name", "Lakeside"),
                ("school_enabled", "1"),
                ("breakfast_source", &breakfast_value),
                ("lunch_source", &lunch_value),
            ],
        )
        .await;
        save(
            &app,
            &[("meal_action", "add_source"), ("meal_source", "middle.ics")],
        )
        .await;
        save(
            &app,
            &[
                ("meal_action", "add"),
                ("school_name", "Middle School"),
                ("school_enabled", "1"),
                ("lunch_source", &middle_value),
            ],
        )
        .await;
        let current = config();
        let middle_id = current.meals.schools[1].id.clone();
        assert_ne!(legacy_id, middle_id);
        let multi = wall_with(&app, &["Lunch alias", "Middle source text"]).await;
        let footer = multi.split_once("<footer").unwrap().1;
        assert!(footer.contains("school-meals-multiple"));
        assert_eq!(footer.matches("<time ").count(), 5);
        assert_eq!(footer.matches(r#"data-meal="breakfast""#).count(), 1);
        assert_eq!(footer.matches(r#"data-meal="lunch""#).count(), 2);
        assert!(footer.find("Lakeside").unwrap() < footer.find("Middle School").unwrap());

        save(
            &app,
            &[("meal_action", "move_up"), ("school_id", &middle_id)],
        )
        .await;
        save(
            &app,
            &[
                ("meal_action", "save"),
                ("school_id", &middle_id),
                ("school_name", "Middle School"),
                ("school_enabled", "1"),
                ("breakfast_source", &middle_value),
                ("lunch_source", &lunch_value),
            ],
        )
        .await;
        drop(app);
        let app = open();
        let reordered = wall_with(
            &app,
            &["Lunch alias", "Middle source text", "Breakfast source text"],
        )
        .await;
        let footer = reordered.split_once("<footer").unwrap().1;
        assert!(footer.find("Middle School").unwrap() < footer.find("Lakeside").unwrap());
        assert_eq!(footer.matches("Lunch alias").count(), 2);
        let settings_page = html(request(&app, "/settings?open=school-meals", None).await).await;
        assert!(disclosure_open(&settings_page, "school-meals"));
        assert!(settings_page.contains("2 active schools"));
        assert!(settings_page.contains("Last refreshed"));
        let countdowns = settings_page
            .split_once(r#"id="countdowns""#)
            .unwrap()
            .1
            .split_once("</details>")
            .unwrap()
            .0;
        assert!(!countdowns.contains("Middle source text"));

        save(
            &app,
            &[
                ("meal_action", "save"),
                ("school_id", &legacy_id),
                ("school_name", "Lakeside"),
                ("breakfast_source", &breakfast_value),
                ("lunch_source", &lunch_value),
            ],
        )
        .await;
        let wall = wall_with(&app, &["Middle source text", "Lunch alias"]).await;
        assert!(!wall.contains("school-meals-multiple"));
        assert!(!wall.contains("Middle School"));
        save(
            &app,
            &[
                ("meal_action", "save"),
                ("school_id", &middle_id),
                ("school_name", "Middle School"),
                ("breakfast_source", &middle_value),
                ("lunch_source", &lunch_value),
            ],
        )
        .await;
        assert!(!wall_with(&app, &[]).await.contains("<footer"));

        let removal = [
            ("meal_action", "remove_source"),
            ("meal_source_id", middle_value.as_str()),
        ];
        let before = html(request(&app, "/settings?open=school-meals", None).await).await;
        assert!(before.contains("Remove meal feed middle.ics"));
        assert!(before.contains("Removing this feed also clears it from any schools using it."));
        save(&app, &removal).await;
        save(&app, &removal).await;
        let current = config();
        assert_eq!(current.meals.sources.len(), 2);
        assert!(
            current
                .meals
                .schools
                .iter()
                .all(|school| !school.uses_source(&middle))
        );
        let after = html(request(&app, "/settings?open=school-meals", None).await).await;
        assert!(!after.contains("middle.ics"));
        assert!(meals_directory.join("middle.ics").is_file());
        let stale = submit(
            &app,
            &[
                ("meal_action", "save"),
                ("school_id", &middle_id),
                ("school_name", "Middle School"),
                ("lunch_source", &middle_value),
            ],
        )
        .await;
        assert_eq!(stale.status(), StatusCode::UNPROCESSABLE_ENTITY);

        save(
            &app,
            &[("meal_action", "remove"), ("school_id", &legacy_id)],
        )
        .await;
        save(
            &app,
            &[("meal_action", "remove"), ("school_id", &middle_id)],
        )
        .await;
        save(
            &app,
            &[
                ("meal_action", "remove_source"),
                ("meal_source_id", &lunch_value),
            ],
        )
        .await;
        drop(app);
        let after_removal = config();
        assert!(after_removal.meals.schools.is_empty());
        assert_eq!(
            after_removal
                .meals
                .sources
                .iter()
                .map(meals::Source::id)
                .collect::<Vec<_>>(),
            [breakfast]
        );
        assert_eq!(
            after_removal.display_names.get(&lunch, "Lunch source text"),
            Some("Lunch alias")
        );
        let app = open();
        let lunch_names = app::display_names::Browse::for_source(&lunch).link();
        let names = html(request(&app, lunch_names.split('#').next().unwrap(), None).await).await;
        assert!(disclosure_open(&names, "display-names") && names.contains("Lunch alias"));
        assert!(!wall_with(&app, &[]).await.contains("<footer"));
    }

    #[tokio::test]
    async fn sidebar_modules_are_independent_and_settings_survive_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, r#"{"background":"seasonal"}"#).unwrap();
        let store = settings::Store::open(path.clone(), settings::Config::default()).unwrap();
        let config = store.config();
        assert_eq!(config.sidebar, settings::Sidebar::default());
        let (_, weather) = watch::channel(weather::Snapshot::Unavailable);
        let app = router(DisplayState {
            runtime: Arc::new(Mutex::new(Runtime {
                navigation: remote::Navigation::default(),
                parent: household::Sessions::default(),
                google_sign_in: google::setup::SignIn::default(),
                meals_directory: meals::directory(),
                store,
                config,
                weather,
                calendars: feed::Calendars::fixtures([feed::Source {
                    id: feed::SourceId::Ics("empty-calendar".into()),
                    label: None,
                    fallback_name: None,
                    custom_color: None,
                    snapshot: feed::Snapshot::loaded(Arc::new(calendar::CalendarData::default())),
                }]),
            })),
            #[cfg(feature = "google-validation")]
            google_colors: None,
        });
        let full_width = html(request(&app, "/", None).await).await;
        assert!(!full_width.contains("board-with-sidebar"));
        assert!(!full_width.contains("--sidebar-width"));
        assert!(!full_width.contains("<aside"));
        assert_eq!(full_width.matches(r#"class="week""#).count(), 4);

        let fields = "section=sidebar&sidebar_lookahead=14&sidebar_order=upcoming_first";
        let endpoint = "/settings/configuration";
        for (selected, today, upcoming) in [
            ("&sidebar_today=1&sidebar_show_elapsed=1", true, false),
            ("&sidebar_upcoming=1", false, true),
            ("&sidebar_today=1&sidebar_upcoming=1", true, true),
        ] {
            let response = request(&app, endpoint, Some(&format!("{fields}{selected}"))).await;
            assert_eq!(response.status(), StatusCode::SEE_OTHER);
            assert_eq!(
                response.headers()[LOCATION],
                "/settings?saved=sidebar#sidebar"
            );
            let wall = html(request(&app, "/", None).await).await;
            assert!(wall.contains("board-with-sidebar") && wall.contains("--sidebar-width:20%"));
            assert_eq!(wall.contains("Nothing scheduled today"), today);
            assert_eq!(wall.contains("No upcoming events"), upcoming);
            if today && upcoming {
                assert!(
                    wall.find(r#"data-agenda-module="upcoming""#).unwrap()
                        < wall.find(r#"data-agenda-module="today""#).unwrap()
                );
            }
        }
        let reopened = settings::Store::open(path, settings::Config::default()).unwrap();
        assert_eq!(
            reopened.config().sidebar,
            settings::Sidebar {
                calendar: settings::SidebarModules {
                    today: true,
                    upcoming: true,
                    chores: false,
                    rewards: false,
                },
                agenda: settings::SidebarModules::default(),
                order: settings::SidebarOrder::UpcomingFirst,
                lookahead: 14,
                show_elapsed: false,
            }
        );
        let response = request(&app, endpoint, Some("section=sidebar&sidebar_lookahead=22")).await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(html(response).await.contains("Enter an upcoming lookahead"));
        let response = request(&app, endpoint, Some(fields)).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let restored = html(request(&app, "/", None).await).await;
        assert!(!restored.contains("board-with-sidebar"));
        assert!(!restored.contains("<aside"));
        assert_eq!(restored.matches(r#"class="week""#).count(), 4);
    }

    #[tokio::test]
    async fn event_title_wrapping_defaults_off_and_applies_on_the_next_render() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, r#"{"lighting":"night"}"#).unwrap();
        let store = settings::Store::open(path.clone(), settings::Config::default()).unwrap();
        assert!(!store.config().wrap_event_titles);
        let app = router(DisplayState {
            runtime: Arc::new(Mutex::new(Runtime::new(store, dir.path().into()))),
            #[cfg(feature = "google-validation")]
            google_colors: None,
        });

        let before = html(request(&app, "/", None).await).await;
        assert!(!before.contains("data-wrap-event-titles"));
        assert!(!before.contains("event-wrap-pending"));
        let settings = html(request(&app, "/settings?open=calendar-layout", None).await).await;
        assert!(disclosure_open(&settings, "calendar-layout"));
        assert!(
            settings.contains("Allow event titles to occupy up to two lines in Calendar view.")
        );

        let endpoint = "/settings/configuration";
        let response = request(
            &app,
            endpoint,
            Some("section=calendar_layout&wrap_event_titles=1"),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            response.headers()[LOCATION],
            "/settings?saved=calendar_layout#calendar-layout"
        );
        let after = html(request(&app, "/", None).await).await;
        assert!(after.contains("data-wrap-event-titles"));
        assert!(
            after
                .split_once("</head>")
                .unwrap()
                .0
                .contains("event-wrap-pending")
        );
        fn fit_rules(page: &str) -> &str {
            page.split_once(r#"<style id="calendar-week-fit">"#)
                .unwrap()
                .1
                .split_once("</style>")
                .unwrap()
                .0
        }
        assert_eq!(fit_rules(&before), fit_rules(&after));
        let saved = settings::Store::open(path.clone(), settings::Config::default())
            .unwrap()
            .config();
        assert!(saved.wrap_event_titles);
        assert_eq!(saved.lighting, appearance::Lighting::Night);

        let response = request(&app, endpoint, Some("section=calendar_layout")).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert!(
            !html(request(&app, "/", None).await)
                .await
                .contains("data-wrap-event-titles")
        );
        assert!(
            !settings::Store::open(path, settings::Config::default())
                .unwrap()
                .config()
                .wrap_event_titles
        );
    }

    async fn remote_request(
        app: &Router,
        path: &str,
        host: &str,
        forwarded: bool,
        form: Option<(&str, Option<&str>)>,
    ) -> Response {
        app.clone()
            .oneshot(remote_http_request(path, host, forwarded, form))
            .await
            .unwrap()
    }

    fn remote_http_request(
        path: &str,
        host: &str,
        forwarded: bool,
        form: Option<(&str, Option<&str>)>,
    ) -> Request<Body> {
        let mut request = Request::builder().uri(path).header(HOST, host);
        if forwarded {
            request = request
                .header("x-forwarded-host", host)
                .header("x-forwarded-proto", "https");
        }
        let body = match form {
            Some((fields, origin)) => {
                request = request
                    .method("POST")
                    .header(CONTENT_TYPE, "application/x-www-form-urlencoded");
                if let Some(origin) = origin {
                    request = request.header(ORIGIN, origin);
                }
                Body::from(fields.to_owned())
            }
            None => Body::empty(),
        };
        request.body(body).unwrap()
    }

    async fn edit_household(app: &Router, form: &str) -> Response {
        let host = "127.0.0.1:3030";
        let path = "/remote/household";
        let editor = remote_request(app, path, host, false, None).await;
        let mut request = remote_http_request(
            path,
            host,
            false,
            Some((form, Some("http://127.0.0.1:3030"))),
        );
        request.headers_mut().insert(
            axum::http::header::IF_MATCH,
            editor.headers()[axum::http::header::ETAG].clone(),
        );
        app.clone().oneshot(request).await.unwrap()
    }

    async fn remote_snapshot(app: &Router, action: Option<&str>) -> serde_json::Value {
        let fields = action.map(|action| format!("action={action}"));
        let response = remote_request(
            app,
            "/remote/state",
            "127.0.0.1:3030",
            false,
            fields
                .as_deref()
                .map(|fields| (fields, Some("http://127.0.0.1:3030"))),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        serde_json::from_str(&html(response).await).unwrap()
    }

    #[tokio::test]
    async fn tablet_browses_independently_with_shared_household_settings() {
        let dir = tempfile::tempdir().unwrap();
        let mut defaults = settings::Config::default();
        defaults.weather.mode = settings::WeatherMode::Fixture;
        let store = settings::Store::open(dir.path().join("settings.json"), defaults).unwrap();
        let app = router(DisplayState {
            runtime: Arc::new(Mutex::new(Runtime::new(store, dir.path().into()))),
            #[cfg(feature = "google-validation")]
            google_colors: None,
        });
        let home = html(request(&app, "/tablet", None).await).await;
        assert!(home.contains(">Today</h2>") && home.contains(">Tomorrow</h2>"));
        assert!(home.contains(">Coming up</h2>"));
        assert!(home.contains("weather-current") && !home.contains("weather-days"));
        assert!(!home.contains("view=chores") && !home.contains("view=rewards"));

        let wall = remote_snapshot(&app, Some("previous")).await;
        let today = Local::now().date_naive();
        let date = today + Days::new(14);
        let calendar =
            html(request(&app, &format!("/tablet?view=calendar&date={date}"), None).await).await;
        assert!(calendar.contains("Rolling calendar"));
        assert!(calendar.contains(&format!("mode=agenda&amp;date={date}")));
        let agenda = html(
            request(
                &app,
                &format!("/tablet?view=calendar&mode=agenda&date={date}"),
                None,
            )
            .await,
        )
        .await;
        assert!(agenda.contains("Weekly agenda"));
        assert!(agenda.contains(&format!("datetime=\"{date}\"")));
        assert_eq!(remote_snapshot(&app, None).await, wall);

        let options = |fields| {
            remote_request(
                &app,
                "/settings/chores",
                "127.0.0.1:3030",
                false,
                Some((fields, Some("http://127.0.0.1:3030"))),
            )
        };
        let household = "/tablet/household";
        assert_eq!(
            request(&app, household, None).await.status(),
            StatusCode::NOT_FOUND
        );

        assert_eq!(
            options("action=options&enable=1").await.status(),
            StatusCode::SEE_OTHER
        );
        let chores = html(request(&app, "/tablet?view=chores", None).await).await;
        assert!(chores.contains(">Chores</h1>") && chores.contains("data-my-chores"));
        assert!(!chores.contains("data-rewards-screen"));
        let snapshot: serde_json::Value =
            serde_json::from_str(&html(request(&app, household, None).await).await).unwrap();
        assert!(snapshot["chores"].is_object() && snapshot["rewards"].is_null());

        assert_eq!(
            options("action=options&enable=1&earn_stars=1&enable_rewards=1")
                .await
                .status(),
            StatusCode::SEE_OTHER,
        );
        let home = html(request(&app, "/tablet", None).await).await;
        assert!(home.contains("data-tablet-home-chores") && !home.contains(">Coming up</h2>"));
        assert!(home.contains("view=chores") && !home.contains("view=rewards"));
        for path in ["/tablet?view=chores", "/tablet?view=rewards"] {
            let combined = html(request(&app, path, None).await).await;
            assert!(combined.contains(">Chores &amp; rewards</h1>"));
            assert_eq!(combined.matches("data-members").count(), 1);
            assert!(combined.contains("data-my-chores") && combined.contains("data-redeem-dialog"));
            assert!(!combined.contains("data-manage"));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn remote_and_wall_share_persistent_mode_and_temporary_navigation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let defaults = settings::Config {
            sidebar: settings::Sidebar {
                calendar: settings::SidebarModules {
                    today: true,
                    upcoming: true,
                    ..Default::default()
                },
                ..settings::Sidebar::default()
            },
            ..settings::Config::default()
        };
        let launch = || {
            let store = settings::Store::open(path.clone(), defaults.clone()).unwrap();
            router(DisplayState {
                runtime: Arc::new(Mutex::new(Runtime::new(store, dir.path().into()))),
                #[cfg(feature = "google-validation")]
                google_colors: None,
            })
        };
        let app = launch();
        let today = Local::now().date_naive();
        let week = calendar::week_start(today);
        let current = remote_snapshot(&app, None).await;
        assert_eq!(
            current,
            serde_json::json!({
                "mode": "calendar",
                "start": week.to_string(), "end": (week + Days::new(27)).to_string(),
                "current": true, "previous": true, "next": true,
            })
        );

        let earlier = remote_snapshot(&app, Some("previous")).await;
        assert_eq!(earlier["start"], (week - Days::new(7)).to_string());
        assert_eq!(earlier["end"], (week + Days::new(20)).to_string());
        assert_eq!(earlier["current"], false);
        let wall = html(request(&app, "/", None).await).await;
        assert!(wall.contains(&format!(r#"data-display-start="{}""#, week - Days::new(7))));
        assert!(wall.contains(r#"data-agenda-module="today""#));
        assert!(wall.contains(r#"aria-current="date""#));
        assert_eq!(remote_snapshot(&app, Some("next")).await, current);
        assert!(!path.exists(), "date browsing must not write configuration");

        let _ = remote_snapshot(&app, Some("next")).await;
        let agenda = remote_snapshot(&app, Some("agenda")).await;
        assert_eq!(agenda["start"], today.to_string());
        assert_eq!(agenda["end"], (today + Days::new(13)).to_string());
        assert_eq!(agenda["current"], true);
        let wall = html(request(&app, "/", None).await).await;
        assert!(wall.contains(r#"data-display-mode="agenda""#));
        assert!(!wall.contains("board-with-sidebar"));
        assert_eq!(wall.matches("class=\"weekly-agenda-card").count(), 8);

        let later = remote_snapshot(&app, Some("next")).await;
        assert_eq!(later["start"], (today + Days::new(7)).to_string());
        assert_eq!(later["end"], (today + Days::new(20)).to_string());
        assert_eq!(remote_snapshot(&app, None).await, later);
        let wall = html(request(&app, "/", None).await).await;
        assert!(wall.contains(&format!(r#"data-display-start="{}""#, today + Days::new(7))));
        assert!(!wall.contains("weekly-agenda-today-label"));
        assert_eq!(remote_snapshot(&app, Some("previous")).await, agenda);
        let _ = remote_snapshot(&app, Some("previous")).await;
        assert_eq!(remote_snapshot(&app, Some("today")).await, agenda);

        let _ = remote_snapshot(&app, Some("next")).await;
        tokio::time::advance(std::time::Duration::from_secs(299)).await;
        assert_eq!(remote_snapshot(&app, None).await, later);
        let _ = remote_snapshot(&app, Some("next")).await;
        tokio::time::advance(std::time::Duration::from_secs(1)).await;
        assert_eq!(remote_snapshot(&app, None).await["current"], false);
        tokio::time::advance(std::time::Duration::from_secs(299)).await;
        assert_eq!(remote_snapshot(&app, None).await, agenda);

        let _ = remote_snapshot(&app, Some("next")).await;
        assert_eq!(remote_snapshot(&launch(), None).await, agenda);
        let changed = request(
            &app,
            "/settings/configuration",
            Some("section=calendar_layout&display_mode=calendar&wrap_event_titles=1"),
        )
        .await;
        assert_eq!(changed.status(), StatusCode::SEE_OTHER);
        assert_eq!(remote_snapshot(&app, None).await, current);
        let wall = html(request(&app, "/", None).await).await;
        assert!(wall.contains("data-wrap-event-titles"));
        assert!(wall.contains("board-with-sidebar"));
        assert_eq!(remote_snapshot(&app, Some("toggle")).await, agenda);
        assert!(
            settings::Store::open(path, defaults)
                .unwrap()
                .config()
                .wrap_event_titles
        );
    }

    #[tokio::test]
    async fn remote_checks_the_request_origin_and_only_serves_display_controls() {
        let dir = tempfile::tempdir().unwrap();
        let store = settings::Store::open(
            dir.path().join("settings.json"),
            settings::Config::default(),
        )
        .unwrap();
        let app = router(DisplayState {
            runtime: Arc::new(Mutex::new(Runtime::new(store, dir.path().into()))),
            #[cfg(feature = "google-validation")]
            google_colors: None,
        });
        for (host, forwarded, origin) in [
            ("127.0.0.1:3030", false, None),
            ("127.0.0.1:3030", false, Some("https://elsewhere.test")),
            ("127.0.0.1:3030", false, Some("https://127.0.0.1:3030")),
            ("rebind.test", false, Some("http://rebind.test")),
            ("rebind.test", true, Some("https://rebind.test")),
            (
                "wall.example.ts.net",
                false,
                Some("https://wall.example.ts.net"),
            ),
        ] {
            let response = remote_request(
                &app,
                "/remote/state",
                host,
                forwarded,
                Some(("action=agenda", origin)),
            )
            .await;
            assert_eq!(
                response.status(),
                StatusCode::FORBIDDEN,
                "{host} {origin:?}"
            );
        }
        assert_eq!(remote_snapshot(&app, None).await["mode"], "calendar");
        let host = "wall.example.ts.net:8443";
        let browser = remote_request(&app, "/remote", host, true, None).await;
        assert_eq!(browser.status(), StatusCode::OK);
        assert_eq!(browser.headers()[CACHE_CONTROL], "no-store");
        let browser = html(browser).await;
        assert!(browser.contains("RustyWall Remote") && browser.contains("Return to today"));
        assert!(!browser.contains("/settings") && !browser.contains("event-title"));
        let touch_icon = remote_request(&app, "/remote/icon-192.png", host, true, None).await;
        assert_eq!(touch_icon.status(), StatusCode::OK);
        assert_eq!(touch_icon.headers()[CONTENT_TYPE], "image/png");
        assert_eq!(
            remote_request(&app, "/remote/settings", host, true, None)
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
        let origin = "https://wall.example.ts.net:8443";
        for fields in ["action=delete", "action=agenda&google_token=unexpected"] {
            assert!(
                remote_request(
                    &app,
                    "/remote/state",
                    host,
                    true,
                    Some((fields, Some(origin)))
                )
                .await
                .status()
                .is_client_error()
            );
        }
        let accepted = remote_request(
            &app,
            "/remote/state",
            host,
            true,
            Some(("action=agenda", Some(origin))),
        )
        .await;
        assert_eq!(accepted.status(), StatusCode::OK);
        assert_eq!(remote_snapshot(&app, None).await["mode"], "agenda");
    }

    #[tokio::test]
    async fn display_and_settings_require_localhost_or_tailscale_serve() {
        let dir = tempfile::tempdir().unwrap();
        let store = settings::Store::open(
            dir.path().join("settings.json"),
            settings::Config::default(),
        )
        .unwrap();
        let app = router(DisplayState {
            runtime: Arc::new(Mutex::new(Runtime::new(store, dir.path().into()))),
            #[cfg(feature = "google-validation")]
            google_colors: None,
        });

        for path in ["/", "/settings"] {
            for host in ["127.0.0.1:3030", "localhost:3031"] {
                assert_eq!(
                    remote_request(&app, path, host, false, None).await.status(),
                    StatusCode::OK
                );
            }
            assert_eq!(
                remote_request(&app, path, "unknown.example", false, None)
                    .await
                    .status(),
                StatusCode::FORBIDDEN
            );
            let host = "wall.example.ts.net:8443";
            assert_eq!(
                remote_request(&app, path, host, false, None).await.status(),
                StatusCode::FORBIDDEN
            );
            let served = remote_request(&app, path, host, true, None).await;
            assert_eq!(served.status(), StatusCode::OK);
            assert_eq!(served.headers()[X_FRAME_OPTIONS], "DENY");
            let forwarded = Request::builder()
                .uri(path)
                .header(HOST, host)
                .header("x-forwarded-host", host)
                .header("x-forwarded-proto", "https")
                .header("tailscale-funnel-request", "?1")
                .body(Body::empty())
                .unwrap();
            assert_eq!(
                app.clone().oneshot(forwarded).await.unwrap().status(),
                StatusCode::FORBIDDEN
            );
        }

        let path = "/settings/configuration";
        let data = "section=calendar_layout&display_mode=agenda";
        let rejected = remote_request(
            &app,
            path,
            "unknown.example",
            false,
            Some((data, Some("http://unknown.example"))),
        )
        .await;
        assert_eq!(rejected.status(), StatusCode::FORBIDDEN);
        let accepted = remote_request(
            &app,
            path,
            "wall.example.ts.net:8443",
            true,
            Some((data, Some("https://wall.example.ts.net:8443"))),
        )
        .await;
        assert_eq!(accepted.status(), StatusCode::SEE_OTHER);
    }

    #[tokio::test]
    async fn household_commands_validate_and_synchronize_with_both_wall_views() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let launch = || {
            let store = settings::Store::open(path.clone(), settings::Config::default()).unwrap();
            router(DisplayState {
                runtime: Arc::new(Mutex::new(Runtime::new(store, dir.path().into()))),
                #[cfg(feature = "google-validation")]
                google_colors: None,
            })
        };
        let app = launch();
        let host = "127.0.0.1:3030";
        let origin = "http://127.0.0.1:3030";
        let missing = remote_request(&app, "/remote/chores", host, false, None).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        let forbidden = remote_request(
            &app,
            "/settings/chores",
            "rebind.test",
            false,
            Some(("action=options&enable=1", Some("http://rebind.test"))),
        )
        .await;
        assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);
        let options = remote_request(
            &app,
            "/settings/chores",
            host,
            false,
            Some(("action=options&enable=1&earn_stars=1", Some(origin))),
        )
        .await;
        assert_eq!(options.status(), StatusCode::SEE_OTHER);
        assert!(remote_snapshot(&app, None).await["household"].is_object());
        for form in [
            "action=member&title=Alex&color=%23a37e29",
            "action=member&title=Sam&color=%237542a0",
            "action=chore&title=Fold+towels&repeat=once&value=5&chore_enabled=1",
        ] {
            assert_eq!(edit_household(&app, form).await.status(), StatusCode::OK);
        }
        let visibility =
            "section=sidebar&sidebar_lookahead=7&sidebar_calendar_chores=1&sidebar_agenda_chores=1";
        assert_eq!(
            request(&app, "/settings/configuration", Some(visibility))
                .await
                .status(),
            StatusCode::SEE_OTHER
        );
        let settings = html(request(&app, "/settings?open=household", None).await).await;
        assert!(disclosure_open(&settings, "household"));
        assert!(settings.contains("Parent PIN") && !settings.contains("Fold towels"));
        let editors =
            html(remote_request(&app, "/remote/household", host, false, None).await).await;
        assert!(editors.contains("Stars earned") && editors.contains("Fold towels"));
        assert!(editors.contains("aria-label=\"Earn 5 stars\""));
        let gold_fill = r##"fill="#f4bc48""##;
        assert!(editors.contains(gold_fill));
        let remote = html(remote_request(&app, "/remote", host, false, None).await).await;
        assert!(remote.contains(gold_fill));
        assert!(remote.contains("data-manage") && !remote.contains("<progress"));
        let view: serde_json::Value = serde_json::from_str(
            &html(remote_request(&app, "/remote/chores", host, false, None).await).await,
        )
        .unwrap();
        let chore = view["entries"][0]["id"].as_str().unwrap();
        let version = view["entries"][0]["version"].as_str().unwrap();
        let first = view["members"][0]["id"].as_str().unwrap();
        let second = view["members"][1]["id"].as_str().unwrap();

        let wall = html(request(&app, "/", None).await).await;
        assert!(wall.contains(r#"data-agenda-module="chores""#) && wall.contains("Fold towels"));
        assert!(wall.contains(gold_fill));
        let _ = remote_snapshot(&app, Some("agenda")).await;
        let wall = html(request(&app, "/", None).await).await;
        assert!(wall.contains(r#"data-agenda-module="chores""#) && wall.contains("weekly-agenda"));
        assert!(!wall.contains("data-chore-action"));

        let first_form =
            format!("action=claim&member={first}&occurrence={chore}&version={version}");
        let second_form =
            format!("action=claim&member={second}&occurrence={chore}&version={version}");
        let (a, b) = tokio::join!(
            remote_request(
                &app,
                "/remote/chores",
                host,
                false,
                Some((&first_form, Some(origin)))
            ),
            remote_request(
                &app,
                "/remote/chores",
                host,
                false,
                Some((&second_form, Some(origin)))
            ),
        );
        assert!(matches!(
            (a.status(), b.status()),
            (StatusCode::OK, StatusCode::CONFLICT) | (StatusCode::CONFLICT, StatusCode::OK)
        ));
        let (winner, other, accepted) = if a.status() == StatusCode::OK {
            (first, second, a)
        } else {
            (second, first, b)
        };
        let claimed: serde_json::Value = serde_json::from_str(&html(accepted).await).unwrap();
        let version = claimed["household"]["entries"][0]["version"]
            .as_str()
            .unwrap();
        let wall = html(request(&app, "/", None).await).await;
        assert!(wall.contains("aria-label=\"Incomplete\""));
        assert!(wall.contains("aria-label=\"Earn 5 stars\""));
        let complete =
            format!("action=complete&member={winner}&occurrence={chore}&version={version}");
        let outsider =
            format!("action=complete&member={other}&occurrence={chore}&version={version}");
        assert_eq!(
            remote_request(
                &app,
                "/remote/chores",
                host,
                false,
                Some((&outsider, Some(origin)))
            )
            .await
            .status(),
            StatusCode::CONFLICT
        );
        let cross_origin = remote_request(
            &app,
            "/remote/chores",
            host,
            false,
            Some((&complete, Some("https://elsewhere.test"))),
        )
        .await;
        assert_eq!(cross_origin.status(), StatusCode::FORBIDDEN);
        let injected = format!("{complete}&stars=999");
        assert!(
            remote_request(
                &app,
                "/remote/chores",
                host,
                false,
                Some((&injected, Some(origin)))
            )
            .await
            .status()
            .is_client_error()
        );
        assert_eq!(
            remote_request(
                &app,
                "/remote/chores",
                host,
                false,
                Some((&complete, Some(origin)))
            )
            .await
            .status(),
            StatusCode::OK
        );
        assert_eq!(
            remote_request(
                &app,
                "/remote/chores",
                host,
                false,
                Some((&complete, Some(origin)))
            )
            .await
            .status(),
            StatusCode::CONFLICT
        );

        let restarted = launch();
        let reopened: serde_json::Value = serde_json::from_str(
            &html(remote_request(&restarted, "/remote/chores", host, false, None).await).await,
        )
        .unwrap();
        let winner = reopened["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|member| member["id"] == winner)
            .unwrap();
        assert_eq!(winner["balance"], 5);
        assert_eq!(reopened["entries"][0]["done"], true);
        let wall = html(request(&restarted, "/", None).await).await;
        assert!(wall.contains("chore-wall-done"));
        assert!(wall.contains("chore-title-done") && wall.contains("aria-label=\"Complete\""));
        assert!(!wall.contains("aria-label=\"Earn 5 stars\""));
        assert!(!wall.contains("chore-wall-progress"));
        let response = remote_request(
            &restarted,
            "/settings/chores",
            host,
            false,
            Some(("action=options&enable=1", Some(origin))),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let plain =
            html(remote_request(&restarted, "/remote/chores", host, false, None).await).await;
        assert!(!plain.contains("\"balance\"") && !plain.contains("\"stars\":5"));
        let wall = html(request(&restarted, "/", None).await).await;
        assert!(!wall.contains("class=\"chore-stars\""));
        let editors =
            html(remote_request(&restarted, "/remote/household", host, false, None).await).await;
        assert!(!editors.contains("Stars earned"));
    }

    #[tokio::test]
    async fn parent_mode_supports_loopback_and_https_with_expiring_sessions() {
        use axum::http::header::{COOKIE, ETAG, IF_MATCH, RETRY_AFTER, SET_COOKIE};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let launch = || {
            let store = settings::Store::open(path.clone(), settings::Config::default()).unwrap();
            router(DisplayState {
                runtime: Arc::new(Mutex::new(Runtime::new(store, dir.path().into()))),
                #[cfg(feature = "google-validation")]
                google_colors: None,
            })
        };
        let app = launch();
        let host = "wall.example.ts.net:8443";
        let origin = "https://wall.example.ts.net:8443";
        let local = "127.0.0.1:3030";
        let local_origin = "http://127.0.0.1:3030";
        let settings_path = "/settings/chores";
        let editors = "/remote/household";
        let unlock = "/remote/household/unlock";
        let lock = "/remote/household/lock";

        let send = |path: &'static str, form: Option<&'static str>| {
            remote_request(
                &app,
                path,
                host,
                true,
                form.map(|form| (form, Some(origin))),
            )
        };
        let local_send = |path: &'static str, form: Option<&'static str>| {
            remote_request(
                &app,
                path,
                local,
                false,
                form.map(|form| (form, Some(local_origin))),
            )
        };
        let pin = "pin=028642";
        assert_eq!(
            local_send(settings_path, Some("action=options&enable=1"))
                .await
                .status(),
            StatusCode::SEE_OTHER
        );
        let set_pin = "action=set_pin&pin=028642";
        assert_eq!(
            local_send(settings_path, Some(set_pin)).await.status(),
            StatusCode::SEE_OTHER
        );
        assert_eq!(send(editors, None).await.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            local_send(editors, None).await.status(),
            StatusCode::UNAUTHORIZED
        );
        for (http_host, http_origin) in [
            ("192.168.1.10:3030", "http://192.168.1.10:3030"),
            (host, "http://wall.example.ts.net:8443"),
        ] {
            let response = remote_request(
                &app,
                unlock,
                http_host,
                false,
                Some((pin, Some(http_origin))),
            )
            .await;
            assert_eq!(response.status(), StatusCode::FORBIDDEN);
            assert!(!response.headers().contains_key(SET_COOKIE));
        }
        let cross_origin = remote_request(
            &app,
            unlock,
            host,
            true,
            Some((pin, Some("https://elsewhere.test"))),
        )
        .await;
        assert_eq!(cross_origin.status(), StatusCode::FORBIDDEN);

        for _ in 0..4 {
            assert_eq!(
                send(unlock, Some("pin=0000")).await.status(),
                StatusCode::UNAUTHORIZED
            );
        }
        let unlocked = send(unlock, Some(pin)).await;
        assert_eq!(unlocked.status(), StatusCode::OK);
        assert_eq!(unlocked.headers()[CACHE_CONTROL], "no-store");
        assert_eq!(unlocked.headers()["x-parent-session-seconds"], "900");
        let cookie = unlocked.headers()[SET_COOKIE].to_str().unwrap();
        assert!(
            cookie
                .contains("Path=/remote/household; Secure; HttpOnly; SameSite=Strict; Max-Age=900")
        );
        let token = cookie.split(';').next().unwrap();
        let throttled = local_send(unlock, Some(pin)).await;
        assert_eq!(throttled.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(throttled.headers().contains_key(RETRY_AFTER));
        let tag = unlocked.headers()[ETAG].clone();

        let authorized = |path, form: Option<&str>, at: &str| {
            let origin = format!("https://{at}");
            let mut request = remote_http_request(
                path,
                at,
                true,
                form.map(|form| (form, Some(origin.as_str()))),
            );
            request.headers_mut().insert(COOKIE, token.parse().unwrap());
            request.headers_mut().insert(IF_MATCH, tag.clone());
            request
        };
        assert_eq!(
            app.clone()
                .oneshot(authorized(editors, None, "wall.example.ts.net"))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            app.clone()
                .oneshot(authorized("/remote/settings", None, host))
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
        let options = authorized(editors, Some("action=options&enable=1"), host);
        assert_eq!(
            app.clone().oneshot(options).await.unwrap().status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
        let edit = "action=member&title=Alex&color=%23a37e29";
        let updated = app
            .clone()
            .oneshot(authorized(editors, Some(edit), host))
            .await
            .unwrap();
        assert!(html(updated).await.contains("Alex"));
        assert_eq!(
            app.clone()
                .oneshot(authorized(editors, Some(edit), host))
                .await
                .unwrap()
                .status(),
            StatusCode::PRECONDITION_FAILED
        );

        let restarted = launch();
        assert_eq!(
            restarted
                .oneshot(authorized(editors, None, host))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        tokio::time::pause();
        tokio::time::advance(std::time::Duration::from_secs(901)).await;
        assert_eq!(
            app.clone()
                .oneshot(authorized(editors, None, host))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        tokio::time::resume();

        let unlocked = local_send(unlock, Some(pin)).await;
        assert_eq!(unlocked.status(), StatusCode::OK);
        let cookie = unlocked.headers()[SET_COOKIE].to_str().unwrap();
        assert!(cookie.starts_with("rustywall-parent-local="));
        assert!(cookie.contains("Path=/remote/household; HttpOnly; SameSite=Strict; Max-Age=900"));
        let token = cookie.split(';').next().unwrap();
        let local_session = |path, form| {
            let mut request = remote_http_request(path, local, false, form);
            request.headers_mut().insert(COOKIE, token.parse().unwrap());
            request
                .headers_mut()
                .insert(IF_MATCH, unlocked.headers()[ETAG].clone());
            request
        };
        let edit = Some((
            "action=member&title=Sam&color=%237542a0",
            Some(local_origin),
        ));
        let updated = app
            .clone()
            .oneshot(local_session(editors, edit))
            .await
            .unwrap();
        assert!(html(updated).await.contains("Sam"));
        let logout = local_session(lock, Some(("", Some(local_origin))));
        assert_eq!(
            app.clone().oneshot(logout).await.unwrap().status(),
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            app.clone()
                .oneshot(local_session(editors, None))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            local_send(settings_path, Some("action=remove_pin"))
                .await
                .status(),
            StatusCode::SEE_OTHER
        );
        assert_eq!(local_send(editors, None).await.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn reward_routes_serialize_redemptions_and_keep_parent_actions_isolated() {
        use axum::http::header::{COOKIE, ETAG, IF_MATCH, SET_COOKIE};
        use serde_json::Value;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let launch = || {
            let store = settings::Store::open(path.clone(), settings::Config::default()).unwrap();
            router(DisplayState {
                runtime: Arc::new(Mutex::new(Runtime::new(store, dir.path().into()))),
                #[cfg(feature = "google-validation")]
                google_colors: None,
            })
        };
        let app = launch();
        let host = "127.0.0.1:3030";
        let origin = "http://127.0.0.1:3030";
        let rewards_path = "/remote/rewards";
        let admin_path = "/remote/household/rewards";

        assert_eq!(
            remote_request(&app, rewards_path, host, false, None)
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            remote_request(
                &app,
                "/settings/chores",
                host,
                false,
                Some((
                    "action=options&enable=1&earn_stars=1&enable_rewards=1",
                    Some(origin),
                ))
            )
            .await
            .status(),
            StatusCode::SEE_OTHER
        );
        for form in [
            "action=member&title=Lucy&color=%23a37e29",
            "action=member&title=Julia&color=%237542a0",
        ] {
            assert_eq!(edit_household(&app, form).await.status(), StatusCode::OK);
        }
        let read = |app: Router| async move {
            let response = remote_request(&app, rewards_path, host, false, None).await;
            assert_eq!(response.status(), StatusCode::OK);
            serde_json::from_str::<Value>(&html(response).await).unwrap()
        };
        let view = read(app.clone()).await;
        let member = view["members"][0]["id"].as_str().unwrap();
        let exercises = [
            "action=reward&title=Extra+screen+time&value=5&enabled=1".to_owned(),
            "action=save_family&title=Family+outing&value=40".to_owned(),
            format!("action=award&member={member}&value=15"),
        ];
        for form in exercises {
            let response = remote_request(&app, "/remote/household", host, false, None).await;
            let tag = response.headers()[ETAG].clone();
            let submit = || {
                let mut req =
                    remote_http_request(admin_path, host, false, Some((&form, Some(origin))));
                req.headers_mut().insert(IF_MATCH, tag.clone());
                app.clone().oneshot(req)
            };
            assert_eq!(submit().await.unwrap().status(), StatusCode::OK);
            assert_eq!(
                submit().await.unwrap().status(),
                StatusCode::PRECONDITION_FAILED
            );
        }
        let view = read(app.clone()).await;
        let tablet: Value =
            serde_json::from_str(&html(request(&app, "/tablet/household", None).await).await)
                .unwrap();
        assert_eq!(tablet["chores"]["version"], view["version"]);
        assert_eq!(tablet["chores"]["members"], view["members"]);
        assert_eq!(tablet["rewards"], view);
        let reward = view["catalog"][0]["id"].as_str().unwrap();
        let version = view["versions"][member].as_u64().unwrap();
        assert_eq!(view["members"][0]["balance"], 15);
        assert_eq!(view["goals"]["family"]["earned"], 15);
        let editors =
            html(remote_request(&app, "/remote/household", host, false, None).await).await;
        assert!(editors.contains("Manage stars") && editors.contains("Recent activity"));
        assert!(
            editors.contains("Family outing") && editors.contains(r#"aria-label="15 of 40 stars""#)
        );
        assert!(editors.find("Rewards &amp; stars") < editors.find("Household members"));
        assert!(editors.find("Household members") < editors.find("Recent activity"));
        assert!(!editors.contains("Count toward family goal"));
        assert!(!editors.contains("Correct balance"));
        let first = format!(
            "action=redeem&member={member}&reward={reward}&cost=5&version={version}&request=concurrent-first-01"
        );
        let second = format!(
            "action=redeem&member={member}&reward={reward}&cost=5&version={version}&request=concurrent-second-01"
        );
        let (first_result, second_result) = tokio::join!(
            remote_request(
                &app,
                rewards_path,
                host,
                false,
                Some((&first, Some(origin)))
            ),
            remote_request(
                &app,
                rewards_path,
                host,
                false,
                Some((&second, Some(origin)))
            ),
        );
        assert!(matches!(
            (first_result.status(), second_result.status()),
            (StatusCode::OK, StatusCode::CONFLICT) | (StatusCode::CONFLICT, StatusCode::OK)
        ));
        let accepted = if first_result.status() == StatusCode::OK {
            first
        } else {
            second
        };
        let restarted = launch();
        assert_eq!(
            remote_request(
                &restarted,
                rewards_path,
                host,
                false,
                Some((&accepted, Some(origin)))
            )
            .await
            .status(),
            StatusCode::OK
        );
        let view = read(restarted.clone()).await;
        assert_eq!(view["members"][0]["balance"], 10);
        assert_eq!(view["recent"][member].as_array().unwrap().len(), 1);
        assert_eq!(view["goals"]["family"]["earned"], 15);
        assert_eq!(
            remote_request(
                &restarted,
                rewards_path,
                host,
                false,
                Some((&accepted, Some("http://other.test")))
            )
            .await
            .status(),
            StatusCode::FORBIDDEN
        );

        let select = format!("action=select_goal&member={member}&reward={reward}");
        assert_eq!(
            remote_request(
                &restarted,
                rewards_path,
                host,
                false,
                Some((&select, Some(origin)))
            )
            .await
            .status(),
            StatusCode::OK
        );
        let matrix = "section=sidebar&sidebar_lookahead=7&sidebar_agenda_rewards=1";
        assert_eq!(
            request(&restarted, "/settings/configuration", Some(matrix))
                .await
                .status(),
            StatusCode::SEE_OTHER
        );
        let calendar = html(request(&restarted, "/", None).await).await;
        assert!(!calendar.contains(r#"data-agenda-module="rewards""#));
        let _ = remote_snapshot(&restarted, Some("agenda")).await;
        let agenda = html(request(&restarted, "/", None).await).await;
        assert!(
            agenda.contains(r#"data-agenda-module="rewards""#)
                && agenda.contains("Family outing")
                && agenda.contains("Extra screen time")
        );
        assert!(agenda.contains("--sidebar-width:16%"));
        assert!(!agenda.contains("data-redeem"));
        let remote = html(request(&restarted, "/remote", None).await).await;
        assert!(
            remote.contains("data-rewards-screen")
                && remote.contains(r#"data-destination="rewards""#)
        );
        assert!(remote.contains("data-stars-dialog") && remote.contains("data-stars-members"));
        assert!(remote.contains(r#"value="remove_stars""#));
        assert!(!remote.contains(r#"name="reason""#));

        assert_eq!(
            remote_request(
                &restarted,
                "/settings/chores",
                host,
                false,
                Some(("action=set_pin&pin=082516", Some(origin),))
            )
            .await
            .status(),
            StatusCode::SEE_OTHER
        );
        let removal = format!("action=remove_stars&member={member}&value=12");
        assert_eq!(
            remote_request(
                &restarted,
                admin_path,
                host,
                false,
                Some((&removal, Some(origin)))
            )
            .await
            .status(),
            StatusCode::UNAUTHORIZED
        );
        let unlock = remote_request(
            &restarted,
            "/remote/household/unlock",
            host,
            false,
            Some(("pin=082516", Some(origin))),
        )
        .await;
        assert_eq!(unlock.status(), StatusCode::OK);
        let cookie = unlock.headers()[SET_COOKIE]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap();
        for (form, expected) in [
            (
                format!("action=remove_stars&member={member}&value=-12"),
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (
                format!("action=award&member={member}&value=0"),
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (removal.clone(), StatusCode::OK),
            (removal, StatusCode::PRECONDITION_FAILED),
        ] {
            let mut req = remote_http_request(admin_path, host, false, Some((&form, Some(origin))));
            req.headers_mut()
                .insert(IF_MATCH, unlock.headers()[ETAG].clone());
            req.headers_mut().insert(COOKIE, cookie.parse().unwrap());
            assert_eq!(
                restarted.clone().oneshot(req).await.unwrap().status(),
                expected
            );
        }
        let view = read(restarted.clone()).await;
        assert_eq!(view["members"][0]["balance"], -2);
        assert_eq!(view["goals"]["family"]["earned"], 15);
        let agenda = html(request(&restarted, "/", None).await).await;
        assert!(agenda.contains(r#"aria-label="15 of 40 stars""#));
        assert!(agenda.contains(r#"aria-label="-2 of 5 stars""#));

        let mut editor = remote_http_request("/remote/household", host, false, None);
        editor.headers_mut().insert(COOKIE, cookie.parse().unwrap());
        let editor = restarted.clone().oneshot(editor).await.unwrap();
        let revision = editor.headers()[ETAG].clone();
        assert!(html(editor).await.contains("data-unfinished-family-goal"));

        let removal =
            format!("action=remove_stars&member={member}&value=3&remove_from_family_goal=1");
        let mut edit = remote_http_request(admin_path, host, false, Some((&removal, Some(origin))));
        edit.headers_mut().insert(IF_MATCH, revision);
        edit.headers_mut().insert(COOKIE, cookie.parse().unwrap());
        let edited = restarted.clone().oneshot(edit).await.unwrap();
        assert_eq!(edited.status(), StatusCode::OK);
        assert!(
            html(edited)
                .await
                .contains("Also applied to the family goal")
        );
        let view = read(launch()).await;
        assert_eq!(view["members"][0]["balance"], -5);
        assert_eq!(view["goals"]["family"]["earned"], 12);
        assert_eq!(
            remote_request(
                &restarted,
                "/settings/chores",
                host,
                false,
                Some(("action=options&enable=1&earn_stars=1", Some(origin),))
            )
            .await
            .status(),
            StatusCode::SEE_OTHER
        );
        assert_eq!(
            remote_request(&restarted, rewards_path, host, false, None)
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
        let agenda = html(request(&restarted, "/", None).await).await;
        assert!(!agenda.contains(r#"data-agenda-module="rewards""#));
        assert!(!agenda.contains("--sidebar-width"));
    }

    #[tokio::test]
    async fn sidebar_matrix_switches_modules_and_width_with_the_view() {
        let dir = tempfile::tempdir().unwrap();
        let store = settings::Store::open(
            dir.path().join("settings.json"),
            settings::Config::default(),
        )
        .unwrap();
        let app = router(DisplayState {
            runtime: Arc::new(Mutex::new(Runtime::new(store, dir.path().into()))),
            #[cfg(feature = "google-validation")]
            google_colors: None,
        });

        let endpoint = "/settings/configuration";
        let shared = "section=sidebar&sidebar_lookahead=7";
        let model = format!("{shared}&sidebar_today=1&sidebar_upcoming=1&sidebar_agenda_chores=1");
        assert_eq!(
            request(&app, endpoint, Some(&model)).await.status(),
            StatusCode::SEE_OTHER
        );
        let settings = html(request(&app, "/settings?open=sidebar", None).await).await;
        assert!(settings.contains("Calendar: Today, Upcoming · Agenda: Off"));
        assert!(settings.contains("Chores in Agenda"));
        assert!(!settings.contains("Show chores on the wall"));
        assert!(!settings.contains(r#"name="sidebar_width""#));
        let calendar = html(request(&app, "/", None).await).await;
        assert!(calendar.contains(r#"data-agenda-module="today""#));
        assert!(calendar.contains(r#"data-agenda-module="upcoming""#));
        assert!(!calendar.contains(r#"data-agenda-module="chores""#));
        assert!(calendar.contains("--sidebar-width:20%"));

        let _ = remote_snapshot(&app, Some("agenda")).await;
        let agenda = html(request(&app, "/", None).await).await;
        assert!(!agenda.contains("board-with-sidebar"));
        assert!(!agenda.contains("--sidebar-width"));
        assert!(agenda.contains("weekly-agenda"));

        let response = remote_request(
            &app,
            "/settings/chores",
            "127.0.0.1:3030",
            false,
            Some((
                "action=options&enable=1&earn_stars=1",
                Some("http://127.0.0.1:3030"),
            )),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            edit_household(&app, "action=member&title=Alex&color=%23a37e29")
                .await
                .status(),
            StatusCode::OK
        );

        let settings = html(request(&app, "/settings?open=sidebar", None).await).await;
        assert!(settings.contains("Calendar: Today, Upcoming · Agenda: Chores"));
        let agenda = html(request(&app, "/", None).await).await;
        assert!(agenda.contains("board-with-sidebar"));
        assert!(agenda.contains(r#"data-agenda-module="chores""#));
        assert!(!agenda.contains(r#"data-agenda-module="today""#));
        assert!(!agenda.contains(r#"data-agenda-module="upcoming""#));
        assert!(agenda.contains("--sidebar-width:16%"));
        assert_eq!(
            remote_snapshot(&app, None).await["household"]["sidebar"],
            true
        );
        let _ = remote_snapshot(&app, Some("calendar")).await;
        assert_eq!(
            remote_snapshot(&app, None).await["household"]["sidebar"],
            false
        );

        let alternate = format!("{shared}&sidebar_agenda_today=1&sidebar_agenda_upcoming=1");
        assert_eq!(
            request(&app, endpoint, Some(&alternate)).await.status(),
            StatusCode::SEE_OTHER
        );
        let calendar = html(request(&app, "/", None).await).await;
        assert!(!calendar.contains("board-with-sidebar"));
        let _ = remote_snapshot(&app, Some("agenda")).await;
        let agenda = html(request(&app, "/", None).await).await;
        assert!(agenda.contains("board-with-sidebar"));
        assert!(agenda.contains(r#"data-agenda-module="today""#));
        assert!(agenda.contains(r#"data-agenda-module="upcoming""#));
        assert!(!agenda.contains(r#"data-agenda-module="chores""#));
        let chores = remote_request(&app, "/remote/chores", "127.0.0.1:3030", false, None).await;
        assert_eq!(chores.status(), StatusCode::OK);
        assert!(html(chores).await.contains(r#""stars":true"#));
    }

    #[tokio::test]
    async fn typography_defaults_and_saves_independently_of_other_appearance_settings() {
        use appearance::{FontScale, Typography};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, r#"{"background":"seasonal","lighting":"night"}"#).unwrap();
        let store = settings::Store::open(path.clone(), settings::Config::default()).unwrap();
        assert_eq!(store.config().typography, Typography::default());
        let app = router(DisplayState {
            runtime: Arc::new(Mutex::new(Runtime::new(store, dir.path().into()))),
            #[cfg(feature = "google-validation")]
            google_colors: None,
        });

        let page = html(request(&app, "/settings?open=display", None).await).await;
        assert!(page.contains(r#"id="typography-heading">Typography</h3>"#));
        for field in [
            "font_header",
            "font_calendar",
            "font_sidebar",
            "font_school_menus",
        ] {
            assert!(page.contains(&format!(
                r#"id="{field}" name="{field}" type="range" value="100" min="75" max="150" step="5""#
            )));
        }

        let endpoint = "/settings/configuration";
        let fields = "section=typography&font_header=75&font_calendar=150&font_sidebar=105&font_school_menus=125";
        let response = request(&app, endpoint, Some(fields)).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            response.headers()[LOCATION],
            "/settings?saved=typography#typography"
        );
        let wall = html(request(&app, "/", None).await).await;
        assert!(wall.contains(r#"data-light="night""#));
        assert!(wall.contains("--header-font-scale:0.75;--calendar-font-scale:1.5;--sidebar-font-scale:1.05;--school-menus-font-scale:1.25"));

        let invalid = fields.replace("font_calendar=150", "font_calendar=149");
        let response = request(&app, endpoint, Some(&invalid)).await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(html(response).await.contains(FontScale::INVALID));

        let response = request(
            &app,
            endpoint,
            Some("section=display&background=seasonal&lighting=day"),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let saved = settings::Store::open(path, settings::Config::default())
            .unwrap()
            .config();
        assert_eq!(saved.lighting, appearance::Lighting::Day);
        assert_eq!(
            saved.typography,
            Typography {
                header: 75.try_into().unwrap(),
                calendar: 150.try_into().unwrap(),
                sidebar: 105.try_into().unwrap(),
                school_menus: 125.try_into().unwrap(),
            }
        );
    }

    #[tokio::test]
    async fn settings_configuration_applies_to_the_wall_and_survives_reopening() {
        const ENV_TOKEN: &str = "test-environment-google-token";
        const ICS_URL: &str = "https://source.example/private-test-calendar";

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let defaults = settings::Config {
            ics: vec![settings::IcsSubscription {
                url: ICS_URL.into(),
                label: None,
            }],
            google: settings::Google {
                ids: Vec::new(),
                token: Some(ENV_TOKEN.into()),
                oauth: None,
            },
            ..settings::Config::default()
        };
        std::fs::write(&path, r#"{"background":"seasonal"}"#).unwrap();
        let store = settings::Store::open(path.clone(), defaults.clone()).unwrap();
        assert_eq!(store.config().season, appearance::Season::Automatic);
        assert_eq!(store.config().lighting, appearance::Lighting::Automatic);
        let app = router(DisplayState {
            runtime: Arc::new(Mutex::new(Runtime {
                navigation: remote::Navigation::default(),
                parent: household::Sessions::default(),
                google_sign_in: google::setup::SignIn::default(),
                meals_directory: meals::directory(),
                store,
                config: defaults.clone(),
                calendars: feed::Calendars::default(),
                weather: weather::start(&defaults.weather, None),
            })),
            #[cfg(feature = "google-validation")]
            google_colors: None,
        });

        let response = request(&app, "/settings", None).await;
        assert_eq!(response.headers()[CACHE_CONTROL], "no-store");
        let settings_html = html(response).await;
        assert!(settings_html.contains(r#"href="/brand/settings.svg""#));
        assert!(settings_html.contains(r#"href="/brand/settings-192.png""#));
        assert!(settings_html.contains(r#"href="/brand/settings.webmanifest""#));
        let panels = [
            "calendars",
            "calendar-layout",
            "display",
            "sidebar",
            "weather",
            "countdowns",
            "household",
            "school-meals",
            "display-names",
        ];
        assert_eq!(
            settings_html.matches(r#"class="settings-section""#).count(),
            panels.len()
        );
        for id in panels {
            assert!(!disclosure_open(&settings_html, id));
        }
        assert!(settings_html.contains("Seasonal scenery · Automatic lighting"));
        assert!(settings_html.contains("Use custom accent"));
        assert!(!settings_html.contains(r#"name="rustywall-settings""#));
        assert!(!settings_html.contains(ENV_TOKEN));
        assert!(!settings_html.contains(ICS_URL));
        assert!(settings_html.contains(r#"id="countdown-picker""#));
        assert_eq!(
            settings_html
                .matches(r#"value="automatic" selected"#)
                .count(),
            2
        );

        let wall = html(request(&app, "/", None).await).await;
        assert!(wall.contains("Sample events"));
        assert!(wall.contains(r#"href="/brand/favicon.svg""#));
        assert!(wall.contains(r#"href="/brand/calendar-192.png""#));
        assert!(wall.contains(r#"href="/brand/calendar.webmanifest""#));
        assert!(!wall.contains(r#"class="legend""#));
        assert!(!wall.contains("data-custom-accent"));
        assert!(!wall.contains("wall-version"));
        let response = request(
            &app,
            "/settings/configuration",
            Some("section=display&background=seasonal&season=winter&lighting=twilight&show_calendar_legend=1&show_wall_version=1&use_custom_calendar_accent=1&calendar_accent=%23446BDD"),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let wall = html(request(&app, "/", None).await).await;
        assert!(
            wall.contains(r#"data-background="seasonal" data-season="winter" data-light="dusk""#)
        );
        assert!(wall.contains("--scenery-shade:0.370;--scenery-warmth:55.0%"));
        assert!(wall.contains("data-custom-accent"));
        assert!(wall.contains("--calendar-accent:#446bdd"));
        assert_eq!(wall.matches(r#"class="legend""#).count(), 1);
        assert!(wall.contains(concat!(
            r#"class="wall-version">v"#,
            env!("CARGO_PKG_VERSION")
        )));
        let (heading, _) = wall
            .split_once(r#"<div class="board-heading">"#)
            .unwrap()
            .1
            .split_once("</div>")
            .unwrap();
        assert!(
            heading
                .split_once("</h1>")
                .unwrap()
                .1
                .contains(r#"aria-label="Calendar colors""#)
        );
        for category in calendar::Category::ALL {
            assert!(wall.contains(&format!(
                r#"<li class="{}">{}</li>"#,
                category.class(),
                category.label()
            )));
        }
        let invalid_accent = request(
            &app,
            "/settings/configuration",
            Some("section=display&background=seasonal&use_custom_calendar_accent=1&calendar_accent=red"),
        )
        .await;
        assert_eq!(invalid_accent.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let saved_appearance = settings::Store::open(path.clone(), defaults.clone())
            .unwrap()
            .config();
        assert!(saved_appearance.show_wall_version);
        let saved_accent = saved_appearance.calendar_accent.unwrap();
        assert_eq!(saved_accent.as_str(), "#446bdd");

        let (display, weather) = tokio::join!(
            request(
                &app,
                "/settings/configuration",
                Some("section=display&background=none&calendar_accent=%23446bdd")
            ),
            request(
                &app,
                "/settings/configuration",
                Some("section=weather&weather_mode=fixture&temperature_unit=celsius")
            ),
        );
        assert_eq!(display.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            display.headers()[LOCATION],
            "/settings?saved=display#display"
        );
        assert_eq!(weather.status(), StatusCode::SEE_OTHER);
        let saved_url = display.headers()[LOCATION]
            .to_str()
            .unwrap()
            .split('#')
            .next()
            .unwrap();
        let saved = html(request(&app, saved_url, None).await).await;
        assert!(disclosure_open(&saved, "display"));
        assert!(saved.contains("Plain white"));
        assert!(saved.contains("Sample forecast"));
        let wall = html(request(&app, "/", None).await).await;
        assert!(wall.contains(r#"data-background="none" data-season="winter" data-light="day""#));
        assert!(wall.contains("Sample weather"));
        assert!(wall.contains("°C"));
        assert!(wall.contains("degrees Celsius"));
        assert!(!wall.contains(r#"class="legend""#));
        assert!(!wall.contains("data-custom-accent"));
        assert!(!wall.contains("--calendar-accent:"));
        assert!(!wall.contains(r#"href="/settings""#));
        assert!(!wall.contains("wall-version"));

        let response = request(
            &app,
            "/settings/configuration",
            Some("section=weather&weather_mode=forecast&location=91%2C0"),
        )
        .await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let invalid = html(response).await;
        assert!(invalid.contains("Enter valid latitude and longitude"));
        assert!(disclosure_open(&invalid, "weather"));
        assert!(!disclosure_open(&invalid, "display"));

        let response = request(
            &app,
            "/settings/configuration",
            Some("section=google&google_ids=&google_token="),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let reopened = settings::Store::open(path.clone(), defaults.clone())
            .unwrap()
            .config();
        assert!(reopened.background == appearance::Background::None);
        assert_eq!(reopened.season, appearance::Season::Winter);
        assert_eq!(reopened.lighting, appearance::Lighting::Twilight);
        assert!(reopened.weather.mode == settings::WeatherMode::Fixture);
        assert!(reopened.weather.provider == defaults.weather.provider);
        assert!(reopened.weather.temperature_unit == settings::TemperatureUnit::Celsius);
        assert_eq!(reopened.google.token.as_deref(), Some(ENV_TOKEN));
        let file = std::fs::read_to_string(&path).unwrap();
        assert!(!file.contains(ENV_TOKEN));
        assert!(!file.contains(ICS_URL));

        let response = request(
            &app,
            "/settings/configuration",
            Some("section=display&background=seasonal&season=automatic&lighting=automatic"),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let automatic = settings::Store::open(path.clone(), defaults.clone())
            .unwrap()
            .config();
        assert_eq!(automatic.season, appearance::Season::Automatic);
        assert_eq!(automatic.lighting, appearance::Lighting::Automatic);

        let feed::SourceId::Ics(id) =
            feed::SourceId::for_ics(&feed::subscription_url(ICS_URL).unwrap())
        else {
            panic!()
        };
        let response = request(
            &app,
            "/settings/configuration",
            Some(&format!("section=ics&remove_ics={id}")),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let response = request(
            &app,
            "/settings/configuration",
            Some("section=google&google_ids=&google_token=new-fixture-token"),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let reopened = settings::Store::open(path, defaults).unwrap().config();
        assert!(reopened.ics.is_empty());
        assert_eq!(reopened.google.token.as_deref(), Some("new-fixture-token"));
        let settings_html = html(request(&app, "/settings?saved=google", None).await).await;
        assert!(!settings_html.contains("new-fixture-token"));
        assert!(settings_html.contains("Settings saved."));
    }

    fn disclosure_open(html: &str, id: &str) -> bool {
        let attribute = format!(r#"id="{id}""#);
        html.split("<details")
            .skip(1)
            .filter_map(|details| details.split_once('>').map(|(attributes, _)| attributes))
            .find(|attributes| attributes.contains(&attribute))
            .unwrap()
            .split_whitespace()
            .any(|attribute| attribute == "open" || attribute.starts_with("open="))
    }

    #[tokio::test]
    async fn removing_an_ics_feed_leaves_the_other_feed_and_its_countdown_available() {
        let dir = tempfile::tempdir().unwrap();
        let date = Local::now().date_naive() + Days::new(2);

        let fixture = |url: &str, label: &str| {
            let subscription = settings::IcsSubscription {
                url: url.into(),
                label: Some(label.into()),
            };
            let id = feed::SourceId::for_ics(&feed::subscription_url(url).unwrap());
            let ics = format!(
                "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:shared-id\nDTSTART;VALUE=DATE:{}\nSUMMARY:{label} event\nEND:VEVENT\nEND:VCALENDAR\n",
                date.format("%Y%m%d"),
            );
            let data = Arc::new(ics::parse(ics.as_bytes(), date, date + Days::new(1)).unwrap());
            let selection =
                countdown::Selection::new(&id, data.occurrences[0].id.clone().unwrap(), false);
            let source = feed::Source {
                id,
                label: subscription.label.clone(),
                fallback_name: None,
                custom_color: None,
                snapshot: feed::Snapshot::loaded(data),
            };
            (subscription, source, selection)
        };
        let (school, school_source, school_countdown) =
            fixture("https://source.example/private-school", "School");
        let (family, family_source, family_countdown) =
            fixture("https://source.example/private-family", "Family");
        let feed::SourceId::Ics(remove_id) = family_source.id.clone() else {
            panic!()
        };
        let mut store = settings::Store::open(
            dir.path().join("settings.json"),
            settings::Config {
                ics: vec![school, family],
                ..settings::Config::default()
            },
        )
        .unwrap();
        store
            .save(settings::Change::Countdowns(
                [school_countdown, family_countdown]
                    .into_iter()
                    .map(|selection| (selection, countdown::Presentation::default()))
                    .collect(),
            ))
            .unwrap();
        let config = store.config();
        let app = router(DisplayState {
            runtime: Arc::new(Mutex::new(Runtime {
                navigation: remote::Navigation::default(),
                parent: household::Sessions::default(),
                google_sign_in: google::setup::SignIn::default(),
                meals_directory: meals::directory(),
                store,
                calendars: feed::Calendars::fixtures([school_source, family_source]),
                weather: weather::start(&config.weather, None),
                config,
            })),
            #[cfg(feature = "google-validation")]
            google_colors: None,
        });

        let response = request(&app, "/settings?browse=true", None).await;
        let settings_html = html(response).await;
        assert!(disclosure_open(&settings_html, "countdowns"));
        assert!(settings_html.contains(r#"id="countdown-picker""#));
        assert!(settings_html.contains("2 countdowns"));
        assert!(settings_html.contains("Add ICS feed"));
        assert!(settings_html.contains("Remove School"));
        assert!(settings_html.contains("Remove Family"));
        assert!(!settings_html.contains("private-school"));
        assert!(!settings_html.contains("private-family"));
        let wall = html(request(&app, "/", None).await).await;
        let (header, _) = wall.split_once("</header>").unwrap();
        assert!(header.contains("School event"));
        assert!(header.contains("Family event"));

        let response = request(
            &app,
            "/settings/configuration",
            Some(&format!("section=ics&remove_ics={remove_id}")),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let settings_html = html(request(&app, "/settings", None).await).await;
        assert!(!settings_html.contains("Remove Family"));
        assert!(settings_html.contains("Calendar disconnected"));
        let wall = html(request(&app, "/", None).await).await;
        let (header, _) = wall.split_once("</header>").unwrap();
        assert!(header.contains("School event"));
        assert!(!wall.contains("Family event"));
    }

    #[tokio::test]
    async fn calendar_management_shows_sync_state_and_persists_color_and_removal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let today = Local::now().date_naive();
        let primary = feed::SourceId::Google("primary-calendar-id".into());
        let secondary = feed::SourceId::Google("secondary-calendar-id".into());
        let mut data = calendar::CalendarData {
            name: Some("Work".into()),
            default_color: Some(calendar::EventColor {
                accent: "#008844".into(),
                detail: "Google calendar color".into(),
            }),
            ..Default::default()
        };
        let event = |title: &str, color| calendar::Occurrence {
            untitled: false,
            id: None,
            title: title.into(),
            start: calendar::Stamp::Date(today),
            end: None,
            color,
        };
        data.add(event("Ordinary event", None), today, today + Days::new(1));
        data.add(
            event(
                "Individual color",
                Some(calendar::EventColor {
                    accent: "#884400".into(),
                    detail: "Google event color".into(),
                }),
            ),
            today,
            today + Days::new(1),
        );
        let defaults = settings::Config {
            google: settings::Google {
                ids: vec!["primary-calendar-id".into(), "secondary-calendar-id".into()],
                token: Some("fixture-access-token".into()),
                oauth: None,
            },
            ..Default::default()
        };
        let app = router(DisplayState {
            runtime: Arc::new(Mutex::new(Runtime {
                navigation: remote::Navigation::default(),
                parent: household::Sessions::default(),
                google_sign_in: google::setup::SignIn::default(),
                meals_directory: meals::directory(),
                store: settings::Store::open(path.clone(), defaults.clone()).unwrap(),
                weather: weather::start(&defaults.weather, None),
                config: defaults.clone(),
                calendars: feed::Calendars::fixtures([
                    feed::Source {
                        id: primary.clone(),
                        label: None,
                        fallback_name: None,
                        custom_color: None,
                        snapshot: feed::Snapshot::loaded(Arc::new(data)),
                    },
                    feed::Source {
                        id: secondary,
                        label: None,
                        fallback_name: None,
                        custom_color: None,
                        snapshot: feed::Snapshot::Unavailable("Access denied.".into()),
                    },
                ]),
            })),
            #[cfg(feature = "google-validation")]
            google_colors: None,
        });

        let page = html(request(&app, "/settings", None).await).await;
        for text in [
            "Work",
            "Synced",
            "Last synced",
            "secondary-calendar-id",
            "Unavailable",
            "Access denied.",
        ] {
            assert!(page.contains(text));
        }
        assert!(page.contains("Show calendar color legend"));
        let wall = html(request(&app, "/", None).await).await;
        assert!(!wall.contains(r#"aria-label="Calendar colors""#));
        let response = request(
            &app,
            "/settings/configuration",
            Some("section=display&background=seasonal&show_calendar_legend=1"),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert!(
            settings::Store::open(path.clone(), defaults.clone())
                .unwrap()
                .config()
                .show_calendar_legend
        );
        let wall = html(request(&app, "/", None).await).await;
        let (header, _) = wall.split_once("</header>").unwrap();
        assert!(header.contains(r#"aria-label="Calendar colors""#));
        assert!(header.contains(r#"style="--event-color:#008844;">Work</li>"#));
        assert!(header.contains("Google Calendar 2"));
        assert!(!header.contains("secondary-calendar-id"));
        assert!(!header.contains("--event-color:#884400"));

        let display = html(request(&app, "/settings?open=display", None).await).await;
        assert!(display.contains("Add legend entry"));
        assert!(display.contains(r##"data-event-color="#884400""##));
        let save_legend = |entries: &str| {
            let mut form = reqwest::Url::parse("http://localhost/").unwrap();
            form.query_pairs_mut()
                .append_pair("section", "display")
                .append_pair("background", "seasonal")
                .append_pair("show_calendar_legend", "1")
                .append_pair("legend_mode", "custom")
                .append_pair("legend_entries", entries);
            form.query().unwrap().to_owned()
        };
        let endpoint = "/settings/configuration";
        let entries = r##"[{"label":" Visits ","color":"#884400"},{"label":"School & Activities","color":"#AABB11"}]"##;
        let response = request(&app, endpoint, Some(&save_legend(entries))).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let custom = html(request(&app, "/", None).await).await;
        let (custom_header, custom_grid) = custom.split_once("</header>").unwrap();
        let visits = custom_header
            .find(r#"style="--event-color:#884400;">Visits</li>"#)
            .unwrap();
        let family = custom_header
            .find(r#"style="--event-color:#aabb11;">School &amp; Activities</li>"#)
            .unwrap();
        assert!(visits < family);
        assert!(!custom_header.contains("Google Calendar 2"));
        assert_eq!(custom_grid, wall.split_once("</header>").unwrap().1);

        for path in ["/tablet?view=calendar", "/tablet?view=calendar&mode=agenda"] {
            let tablet = html(request(&app, path, None).await).await;
            let (_, toolbar) = tablet
                .split_once(r#"<header class="tablet-calendar-toolbar">"#)
                .unwrap();
            let (toolbar, content) = toolbar.split_once("</header>").unwrap();
            let heading = toolbar.find("</h1>").unwrap();
            let legend = toolbar.find(r#"aria-label="Calendar colors""#).unwrap();
            let modes = toolbar.find(r#"aria-label="Calendar view""#).unwrap();
            let period = toolbar.find(r#"aria-label="Date navigation""#).unwrap();
            assert!(heading < legend && legend < modes && modes < period);
            assert!(toolbar.contains(r#"style="--event-color:#884400;">Visits</li>"#));
            assert!(
                toolbar.contains(r#"style="--event-color:#aabb11;">School &amp; Activities</li>"#)
            );
            assert!(!content.contains(r#"aria-label="Calendar colors""#));
            assert!(content.contains("Some calendars are unavailable"));
        }

        let bad = r#"[{"label":"Visits","color":"red"}]"#;
        let response = request(&app, endpoint, Some(&save_legend(bad))).await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let config = settings::Store::open(path.clone(), defaults.clone())
            .unwrap()
            .config();
        assert_eq!(config.legend_entries[0].label, "Visits");
        assert_eq!(config.legend_entries[1].color.as_str(), "#aabb11");
        let editor = html(request(&app, "/settings?open=display", None).await).await;
        assert!(editor.contains(r#"value="Visits""#));
        let calendar_mode =
            "section=display&background=seasonal&show_calendar_legend=1&legend_mode=calendar";
        let custom_mode =
            "section=display&background=seasonal&show_calendar_legend=1&legend_mode=custom";
        assert_eq!(
            request(&app, endpoint, Some(calendar_mode)).await.status(),
            StatusCode::SEE_OTHER
        );
        let automatic = html(request(&app, "/", None).await).await;
        assert!(automatic.contains(r#"style="--event-color:#008844;">Work</li>"#));
        assert!(!automatic.contains("School &amp; Activities"));
        let saved = settings::Store::open(path.clone(), defaults.clone())
            .unwrap()
            .config();
        assert_eq!(saved.legend_entries[0].label, "Visits");
        assert_eq!(
            request(&app, endpoint, Some(custom_mode)).await.status(),
            StatusCode::SEE_OTHER
        );
        let restored = html(request(&app, "/", None).await).await;
        assert!(restored.contains(r#"style="--event-color:#884400;">Visits</li>"#));
        assert_eq!(
            request(&app, endpoint, Some(calendar_mode)).await.status(),
            StatusCode::SEE_OTHER
        );

        let calendar_id = serde_json::to_string(&primary).unwrap();
        let update = |fields: &[(&str, &str)]| {
            let mut form = reqwest::Url::parse("http://localhost/").unwrap();
            form.query_pairs_mut()
                .append_pair("section", "calendar")
                .append_pair("calendar", &calendar_id)
                .extend_pairs(fields.iter().copied());
            form.query().unwrap().to_owned()
        };
        let response = request(
            &app,
            "/settings/configuration",
            Some(&update(&[
                ("calendar_name", "Office"),
                ("use_custom_color", "1"),
                ("calendar_color", "#AABB11"),
            ])),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let config = settings::Store::open(path.clone(), defaults.clone())
            .unwrap()
            .config();
        let preference = config.calendar_preference(&primary).unwrap();
        assert_eq!(preference.name.as_deref(), Some("Office"));
        assert_eq!(
            preference.color.as_ref().map(|color| color.as_str()),
            Some("#aabb11")
        );
        let wall = html(request(&app, "/", None).await).await;
        assert!(wall.contains(r#"style="--event-color:#aabb11;">Office</li>"#));
        assert_eq!(wall.matches("--event-color:#aabb11").count(), 3);
        assert!(!wall.contains("--event-color:#884400"));
        assert!(!wall.contains("--event-color:#008844"));

        let response = request(
            &app,
            "/settings/configuration",
            Some(&update(&[
                ("calendar_name", "Office"),
                ("use_custom_color", "1"),
                ("calendar_color", "invalid"),
            ])),
        )
        .await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let response = request(
            &app,
            "/settings/configuration",
            Some(&update(&[("calendar_name", "Office")])),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let wall = html(request(&app, "/", None).await).await;
        assert!(wall.contains("--event-color:#008844"));
        assert!(wall.contains("--event-color:#884400"));

        let response = request(
            &app,
            "/settings/configuration",
            Some("section=display&background=seasonal"),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let wall = html(request(&app, "/", None).await).await;
        assert!(!wall.contains(r#"aria-label="Calendar colors""#));

        let response = request(
            &app,
            "/settings/configuration",
            Some(&update(&[("remove_calendar", "1")])),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let config = settings::Store::open(path, defaults).unwrap().config();
        assert_eq!(config.google.ids, ["secondary-calendar-id"]);
        assert!(config.calendar_preference(&primary).is_none());
        assert!(config.google.token.is_some());
        let page = html(request(&app, "/settings", None).await).await;
        assert!(!page.contains("primary-calendar-id"));
        assert!(page.contains("secondary-calendar-id"));
    }

    #[tokio::test]
    async fn google_sign_in_requires_the_loopback_origin_and_original_browser() {
        use axum::http::header::{COOKIE, REFERRER_POLICY, SET_COOKIE};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let store = settings::Store::open(path.clone(), settings::Config::default()).unwrap();
        let app = router(DisplayState {
            runtime: Arc::new(Mutex::new(Runtime::new(store, meals::directory()))),
            #[cfg(feature = "google-validation")]
            google_colors: None,
        });

        let body = "client_id=fixture.apps.googleusercontent.com&client_secret=fixture-secret";
        let start = |host, fetch_site| {
            Request::builder()
                .method("POST")
                .uri("/settings/google/connect")
                .header(HOST, host)
                .header("sec-fetch-site", fetch_site)
                .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(body))
                .unwrap()
        };

        let host = "calendar.example.ts.net";
        let mut forwarded = start(host, "same-origin");
        forwarded
            .headers_mut()
            .insert("x-forwarded-host", host.parse().unwrap());
        forwarded
            .headers_mut()
            .insert("x-forwarded-proto", "https".parse().unwrap());
        let response = app.clone().oneshot(forwarded).await.unwrap();
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let response = app
            .clone()
            .oneshot(start(google::oauth::LOOPBACK_HOST, "cross-site"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);

        let response = app
            .clone()
            .oneshot(start(google::oauth::LOOPBACK_HOST, "same-origin"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[CACHE_CONTROL], "no-store");
        assert_eq!(response.headers()[REFERRER_POLICY], "no-referrer");
        let authorization =
            reqwest::Url::parse(response.headers()[LOCATION].to_str().unwrap()).unwrap();
        assert_eq!(authorization.host_str(), Some("accounts.google.com"));
        assert!(!authorization.as_str().contains("fixture-secret"));
        let params: std::collections::BTreeMap<_, _> = authorization.query_pairs().collect();
        let cookie = response.headers()[SET_COOKIE].to_str().unwrap();
        assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Lax"));
        let browser = cookie.split(';').next().unwrap();
        let callback = |nonce, browser: Option<&str>| {
            let mut request = Request::builder()
                .uri(format!(
                    "{}?state={nonce}&error=access_denied",
                    google::oauth::CALLBACK_PATH
                ))
                .header(HOST, google::oauth::LOOPBACK_HOST);
            if let Some(browser) = browser {
                request = request.header(COOKIE, browser);
            }
            request.body(Body::empty()).unwrap()
        };

        for request in [
            callback("incorrect-state", Some(browser)),
            callback(params["state"].as_ref(), None),
        ] {
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(
                response.headers()[LOCATION],
                "/settings?google_error=attempt#calendars"
            );
            assert!(response.headers().get(SET_COOKIE).is_none());
        }
        let response = app
            .clone()
            .oneshot(callback(params["state"].as_ref(), Some(browser)))
            .await
            .unwrap();
        assert_eq!(
            response.headers()[LOCATION],
            "/settings?google_error=cancelled#calendars"
        );
        assert!(
            response.headers()[SET_COOKIE]
                .to_str()
                .unwrap()
                .contains("Max-Age=0")
        );
        let replay = app
            .clone()
            .oneshot(callback(params["state"].as_ref(), Some(browser)))
            .await
            .unwrap();
        assert_eq!(
            replay.headers()[LOCATION],
            "/settings?google_error=attempt#calendars"
        );
        assert!(!path.exists());
        let settings = html(request(&app, "/settings?google_error=cancelled", None).await).await;
        assert!(settings.contains("Google sign-in was cancelled"));
        assert!(!settings.contains("fixture-secret"));
    }

    #[test]
    fn rejects_cross_origin_form_submissions() {
        let mut headers = HeaderMap::new();
        headers.insert(HOST, "127.0.0.1:3030".parse().unwrap());
        headers.insert(ORIGIN, "https://website.example".parse().unwrap());
        assert!(!same_origin(&headers));
        headers.insert("sec-fetch-site", "same-origin".parse().unwrap());
        assert!(!same_origin(&headers));
        headers.insert(ORIGIN, "https://127.0.0.1:3030".parse().unwrap());
        assert!(!same_origin(&headers));
        headers.insert(ORIGIN, "http://127.0.0.1:3030".parse().unwrap());
        assert!(same_origin(&headers));
        headers.insert("sec-fetch-site", "cross-site".parse().unwrap());
        assert!(!same_origin(&headers));
    }

    fn countdown_form(
        action: &str,
        selection: &countdown::Selection,
        extra: &[(&str, &str)],
    ) -> String {
        let reference = serde_json::to_string(selection).unwrap();
        let mut url = reqwest::Url::parse("http://localhost").unwrap();
        url.query_pairs_mut()
            .append_pair("action", action)
            .append_pair("selection", &reference)
            .extend_pairs(extra.iter().copied());
        url.query().unwrap().to_owned()
    }

    #[tokio::test]
    async fn adds_customizes_and_removes_a_countdown_through_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let today = Local::now().date_naive();
        let event_date = today + Days::new(60);
        let data = ics::parse(
            format!(
                "BEGIN:VCALENDAR\nVERSION:2.0\nX-WR-CALNAME:Family\nBEGIN:VEVENT\nUID:trip\nDTSTART;VALUE=DATE:{}\nSUMMARY:Family trip\nEND:VEVENT\nEND:VCALENDAR\n",
                event_date.format("%Y%m%d"),
            ).as_bytes(),
            today,
            today + Days::new(calendar::WINDOW_DAYS),
        ).unwrap();
        let source_id = feed::SourceId::Ics("family-fixture".into());
        let selection =
            countdown::Selection::new(&source_id, data.occurrences[0].id.clone().unwrap(), false);
        let calendars = feed::Calendars::fixtures([feed::Source {
            id: source_id,
            label: None,
            fallback_name: None,
            custom_color: None,
            snapshot: feed::Snapshot::loaded(Arc::new(data)),
        }]);
        let (_, weather) = watch::channel(weather::Snapshot::Unavailable);
        let store = settings::Store::open(path.clone(), settings::Config::default()).unwrap();
        let state = DisplayState {
            runtime: Arc::new(Mutex::new(Runtime {
                navigation: remote::Navigation::default(),
                parent: household::Sessions::default(),
                google_sign_in: google::setup::SignIn::default(),
                meals_directory: meals::directory(),
                store,
                config: settings::Config::default(),
                calendars,
                weather,
            })),
            #[cfg(feature = "google-validation")]
            google_colors: None,
        };
        let response = settings(
            State(state.clone()),
            Query(SettingsQuery {
                q: "trip".into(),
                ..SettingsQuery::default()
            }),
            Query(Default::default()),
        )
        .await
        .into_response();
        let body = axum::body::to_bytes(response.into_body(), 262_144)
            .await
            .unwrap();
        let body = std::str::from_utf8(&body).unwrap();
        assert!(body.contains("Add countdown"));
        assert!(body.contains("Family trip"));
        assert!(body.contains("/settings/countdowns"));

        let form = |action: &str, extra: &[(&str, &str)]| countdown_form(action, &selection, extra);
        let app = router(state.clone());
        let path_to_edit = "/settings/countdowns";
        let response = request(&app, path_to_edit, Some(&form("add", &[]))).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let response = request(&app, path_to_edit, Some(&form("edit", &[("order", "0")]))).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let invalid = html(response).await;
        assert!(disclosure_open(&invalid, "countdowns"));
        assert!(invalid.contains("Enter a positive whole number"));
        let response = request(
            &app,
            path_to_edit,
            Some(&form(
                "edit",
                &[
                    ("display_name", "Vacation <soon>"),
                    ("emoji", "🏖️"),
                    ("order", "2"),
                ],
            )),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);

        let store = settings::Store::open(path, settings::Config::default()).unwrap();
        let mut runtime = Runtime::new(store, meals::directory());
        runtime.calendars = state.runtime.lock().await.calendars.clone();
        let restarted = DisplayState {
            runtime: Arc::new(Mutex::new(runtime)),
            ..state
        };
        let response = home(State(restarted.clone())).await.into_response();
        let body = axum::body::to_bytes(response.into_body(), 262_144)
            .await
            .unwrap();
        let body = std::str::from_utf8(&body).unwrap();
        assert!(body.contains(r#"class="countdown-unit">days</span>"#));
        assert!(body.contains("60"));
        assert!(body.contains("Vacation &lt;soon&gt;"));
        assert!(body.contains("🏖️"));
        assert_eq!(body.matches(r#"class="week""#).count(), 4);
        assert!(!body.contains(r#"class="event-title">Family trip"#));

        let app = router(restarted.clone());
        let body = html(request(&app, "/settings?countdowns=true", None).await).await;
        assert!(body.contains(r#"class="countdown-preview""#));
        assert!(body.contains("Vacation &lt;soon&gt;"));
        assert!(body.contains("🏖️"));

        let response = request(&app, path_to_edit, Some(&form("edit", &[]))).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let body = html(request(&app, "/", None).await).await;
        assert!(body.contains("Family trip"));
        assert!(!body.contains("Vacation"));

        let response = request(&app, path_to_edit, Some(&form("remove", &[]))).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert!(restarted.runtime.lock().await.config.countdowns.is_empty());
        let response = request(&app, path_to_edit, Some(&form("edit", &[("order", "2")]))).await;
        assert_eq!(response.status(), StatusCode::CONFLICT);
        assert!(restarted.runtime.lock().await.config.countdowns.is_empty());
    }

    #[tokio::test]
    async fn serves_home_screen_assets_for_the_calendar_settings_and_remote() {
        let dir = tempfile::tempdir().unwrap();
        let store = settings::Store::open(
            dir.path().join("settings.json"),
            settings::Config::default(),
        )
        .unwrap();
        let app = router(DisplayState {
            runtime: Arc::new(Mutex::new(Runtime::new(store, dir.path().into()))),
            #[cfg(feature = "google-validation")]
            google_colors: None,
        });
        for (start, label, manifest_path, icon_path) in [
            (
                "/",
                "RustyWall",
                "/brand/calendar.webmanifest",
                "/brand/calendar",
            ),
            (
                "/settings",
                "RustyWall Settings",
                "/brand/settings.webmanifest",
                "/brand/settings",
            ),
            (
                "/remote",
                "RustyWall Remote",
                "/remote/manifest.webmanifest",
                "/remote/icon",
            ),
        ] {
            let page = html(request(&app, start, None).await).await;
            let version = concat!("RustyWall v", env!("CARGO_PKG_VERSION"));
            assert_eq!(page.contains(version), start != "/");
            assert!(page.contains(r#"rel="apple-touch-icon""#));
            assert!(page.contains(&format!(r#"href="{icon_path}-192.png""#)));
            assert!(page.contains(&format!(r#"href="{manifest_path}""#)));
            let manifest = request(&app, manifest_path, None).await;
            assert_eq!(
                manifest.headers()[CONTENT_TYPE],
                "application/manifest+json"
            );
            let manifest: serde_json::Value = serde_json::from_str(&html(manifest).await).unwrap();
            assert_eq!(manifest["name"], label);
            assert_eq!(manifest["id"], start);
            assert_eq!(manifest["start_url"], start);
            assert_eq!(manifest["scope"], start);
            assert_eq!(manifest["display"], "standalone");
            for (index, size) in [192u32, 512].into_iter().enumerate() {
                let src = manifest["icons"][index]["src"].as_str().unwrap();
                assert_eq!(src, format!("{icon_path}-{size}.png"));
                assert_eq!(manifest["icons"][index]["sizes"], format!("{size}x{size}"));
                let image = request(&app, src, None).await;
                assert_eq!(image.headers()[CONTENT_TYPE], "image/png");
                let bytes = axum::body::to_bytes(image.into_body(), 1_048_576)
                    .await
                    .unwrap();
                assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
                assert_eq!(&bytes[16..20], &size.to_be_bytes());
                assert_eq!(&bytes[20..24], &size.to_be_bytes());
            }
        }
        let fallback = request(&app, "/favicon.ico", None).await;
        assert_eq!(fallback.headers()[CONTENT_TYPE], "image/vnd.microsoft.icon");
    }

    #[tokio::test]
    async fn serves_the_lato_faces_referenced_by_the_stylesheet() {
        let (_, css) = stylesheet().await;
        for (name, mime, signature) in [
            ("Lato-Light.ttf", "font/ttf", b"\x00\x01\x00\x00"),
            ("Lato-Regular.woff2", "font/woff2", b"wOF2"),
            ("Lato-Medium.woff2", "font/woff2", b"wOF2"),
            ("Lato-SemiBold.woff2", "font/woff2", b"wOF2"),
        ] {
            assert!(css.contains(&format!("url(\"/fonts/lato/{name}\")")));
            let response = lato_font(Path(name.to_owned())).await.into_response();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()[CONTENT_TYPE], mime);
            let bytes = axum::body::to_bytes(response.into_body(), 1_048_576)
                .await
                .unwrap();
            assert!(bytes.starts_with(signature));
        }

        let missing = lato_font(Path("missing.woff2".to_owned()))
            .await
            .into_response();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn serves_the_seasonal_assets() {
        let (_, css) = stylesheet().await;
        for season in ["spring", "summer", "autumn", "winter"] {
            let name = format!("{season}-illustrated.webp");
            assert!(css.contains(&format!("url(\"/scenery/{name}\")")));
            let response = scenery(Path(name)).await.into_response();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()[CONTENT_TYPE], "image/webp");
            let bytes = axum::body::to_bytes(response.into_body(), 1_048_576)
                .await
                .unwrap();
            assert!(bytes.starts_with(b"RIFF"));
            assert_eq!(&bytes[8..12], b"WEBP");
            let legacy = scenery(Path(format!("{season}.jpg"))).await.into_response();
            assert_eq!(legacy.status(), StatusCode::OK);
            assert_eq!(legacy.headers()[CONTENT_TYPE], "image/webp");
            let legacy_bytes = axum::body::to_bytes(legacy.into_body(), 1_048_576)
                .await
                .unwrap();
            assert_eq!(legacy_bytes, bytes);
        }

        let missing = scenery(Path("unknown.jpg".to_owned()))
            .await
            .into_response();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    }
}
