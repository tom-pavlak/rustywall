use std::{net::IpAddr, time::Duration};

use axum::{
    Form, Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{
        HeaderMap, Method, StatusCode, Uri,
        header::{CACHE_CONTROL, CONTENT_TYPE, HOST, ORIGIN},
        uri::Authority,
    },
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use chrono::{Days, Local, NaiveDate};
use leptos::prelude::RenderHtml;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use crate::{
    DisplayState, app,
    appearance::DisplayMode,
    brand_file,
    calendar::{DAYS_PER_WEEK, WINDOW_DAYS, week_start},
    chores, lato_font, settings,
};

const NAV_LIMIT: i8 = 4;
pub const NAVIGATION_DAYS: u64 = NAV_LIMIT as u64 * DAYS_PER_WEEK as u64;
const NAVIGATION_TIMEOUT: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
pub struct Navigation {
    shift: i8,
    until: Option<Instant>,
}

impl Navigation {
    fn shift(&self, now: Instant) -> i8 {
        if self.until.is_some_and(|until| until > now) {
            self.shift
        } else {
            0
        }
    }

    fn navigate(&mut self, action: Action, now: Instant) {
        let shift = self.shift(now);
        self.shift = match action {
            Action::Previous => (shift - 1).max(-NAV_LIMIT),
            Action::Next => (shift + 1).min(NAV_LIMIT),
            _ => 0,
        };
        self.until = (self.shift != 0).then_some(now + NAVIGATION_TIMEOUT);
    }

    pub fn snapshot(&self, mode: DisplayMode, today: NaiveDate, now: Instant) -> Snapshot {
        let shift = self.shift(now);
        let days = Days::new(u64::from(shift.unsigned_abs()) * DAYS_PER_WEEK as u64);
        let anchor = if shift < 0 {
            today - days
        } else {
            today + days
        };
        let (start, end) = date_range(mode, anchor);
        Snapshot {
            mode,
            anchor,
            start,
            end,
            current: shift == 0,
            previous: shift > -NAV_LIMIT,
            next: shift < NAV_LIMIT,
            household: None,
        }
    }
}

pub fn date_range(mode: DisplayMode, anchor: NaiveDate) -> (NaiveDate, NaiveDate) {
    match mode {
        DisplayMode::Calendar => {
            let start = week_start(anchor);
            (start, start + Days::new(WINDOW_DAYS - 1))
        }
        DisplayMode::Agenda => (anchor, anchor + Days::new(2 * DAYS_PER_WEEK as u64 - 1)),
    }
}

#[derive(Serialize)]
pub struct Snapshot {
    mode: DisplayMode,
    #[serde(skip)]
    pub anchor: NaiveDate,
    start: NaiveDate,
    end: NaiveDate,
    current: bool,
    previous: bool,
    next: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub household: Option<HouseholdStatus>,
}

#[derive(Serialize)]
pub struct HouseholdStatus {
    pub version: String,
    pub sidebar: bool,
    pub rewards: bool,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Action {
    Calendar,
    Agenda,
    Toggle,
    Previous,
    Next,
    Today,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Command {
    action: Action,
}

pub fn routes() -> Router<DisplayState> {
    Router::new()
        .route("/remote", get(page))
        .route("/remote/", get(page))
        .route("/remote/state", get(state).post(command))
        .route("/remote/chores", get(chore_state).post(chore_command))
        .route("/remote/rewards", get(rewards_state).post(rewards_command))
        .merge(crate::household::routes().layer(DefaultBodyLimit::max(8192)))
        .route(
            "/remote/style.css",
            get(|| async {
                asset(
                    "text/css; charset=utf-8",
                    concat!(
                        include_str!("../style/interface.css"),
                        include_str!("../style/settings.css"),
                        include_str!("../style/chores.css"),
                        include_str!("../style/remote.css")
                    )
                    .as_bytes(),
                )
            }),
        )
        .route(
            "/remote/app.js",
            get(|| async {
                asset(
                    "text/javascript; charset=utf-8",
                    concat!(
                        include_str!("app/remote-chores.js"),
                        "\n",
                        include_str!("app/remote-rewards.js"),
                        "\n",
                        include_str!("app/remote-household.js"),
                        "\n",
                        include_str!("app/remote.js")
                    )
                    .as_bytes(),
                )
            }),
        )
        .route(
            "/remote/lato.woff2",
            get(|| async { lato_font(axum::extract::Path("Lato-Regular.woff2".into())).await }),
        )
        .route(
            "/remote/icon.svg",
            get(|| async {
                asset(
                    "image/svg+xml",
                    include_bytes!("../assets/brand/favicon.svg"),
                )
            }),
        )
        .route(
            "/remote/icon-192.png",
            get(|| async { brand_file("calendar-192.png") }),
        )
        .route(
            "/remote/icon-512.png",
            get(|| async { brand_file("calendar-512.png") }),
        )
        .route(
            "/remote/manifest.webmanifest",
            get(|| async {
                asset(
                    "application/manifest+json",
                    include_bytes!("../assets/brand/remote.webmanifest"),
                )
            }),
        )
        .layer(DefaultBodyLimit::max(256))
        .route_layer(middleware::from_fn(protect))
}

async fn rewards_state(State(state): State<DisplayState>) -> Response {
    let runtime = state.runtime.lock().await;
    match runtime
        .store
        .chores
        .data
        .rewards_view(Local::now().date_naive())
    {
        Some(view) => ([(CACHE_CONTROL, "no-store")], Json(view)).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn rewards_command(
    State(state): State<DisplayState>,
    Form(command): Form<crate::rewards::Command>,
) -> Response {
    let result = tokio::spawn(async move {
        let mut runtime = state.runtime.lock().await;
        let now = Local::now();
        let mut store = (*runtime.store.chores).clone();
        let (status, message) = match store.data.reward_command(command, now.to_utc()) {
            Ok(changed) => {
                if changed && runtime.save_chores(store).await.is_err() {
                    return StatusCode::INTERNAL_SERVER_ERROR.into_response();
                }
                (StatusCode::OK, None)
            }
            Err(message) => (StatusCode::CONFLICT, Some(message)),
        };
        (
            status,
            [(CACHE_CONTROL, "no-store")],
            Json(serde_json::json!({
                "message": message,
                "view": runtime.store.chores.data.rewards_view(now.date_naive()),
            })),
        )
            .into_response()
    })
    .await;
    result.unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn asset(mime: &'static str, bytes: &'static [u8]) -> impl IntoResponse {
    ([(CONTENT_TYPE, mime)], bytes)
}

// This server binds to loopback. Serve preserves Host and supplies these
// forwarding headers on its HTTPS hop. Browsers cannot choose Host.
pub(super) fn allowed_origin(headers: &HeaderMap) -> Option<(&'static str, Authority)> {
    if headers.contains_key("tailscale-funnel-request") {
        return None;
    }
    let authority: Authority = headers.get(HOST)?.to_str().ok()?.parse().ok()?;
    let hostname = authority.host().to_ascii_lowercase();
    if hostname == "localhost"
        || hostname
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
    {
        return Some(("http", authority));
    }

    let tailnet = hostname.strip_suffix(".ts.net").filter(|prefix| {
        prefix.contains('.')
            && prefix.split('.').all(|label| {
                !label.is_empty()
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
    });
    if tailnet.is_some()
        && headers
            .get("x-forwarded-proto")
            .is_some_and(|value| value == "https")
        && headers
            .get("x-forwarded-host")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|host| host.eq_ignore_ascii_case(authority.as_str()))
    {
        Some(("https", authority))
    } else {
        None
    }
}

pub(super) fn matches_origin(
    origin: &axum::http::HeaderValue,
    scheme: &str,
    host: &Authority,
) -> bool {
    let origin = origin
        .to_str()
        .ok()
        .and_then(|value| value.parse::<Uri>().ok());
    origin.is_some_and(|origin| {
        origin.scheme_str() == Some(scheme)
            && origin
                .authority()
                .is_some_and(|source| source.as_str().eq_ignore_ascii_case(host.as_str()))
            && origin.path() == "/"
            && origin.query().is_none()
    })
}

pub(crate) async fn protect(request: Request, next: Next) -> Response {
    let headers = request.headers();
    let Some((scheme, host)) = allowed_origin(headers) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if request.method() == Method::POST {
        let matching = headers
            .get(ORIGIN)
            .is_some_and(|origin| matches_origin(origin, scheme, &host));
        let cross_origin = headers
            .get("sec-fetch-site")
            .is_some_and(|site| site != "same-origin");
        if !matching || cross_origin {
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert("x-content-type-options", "nosniff".parse().unwrap());
    headers.insert(
        "cross-origin-resource-policy",
        "same-origin".parse().unwrap(),
    );
    response
}

async fn page() -> impl IntoResponse {
    (
        [
            (CACHE_CONTROL, "no-store"),
            (
                axum::http::header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; script-src 'self'; style-src 'self'; style-src-attr 'unsafe-inline'; font-src 'self'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
            ),
        ],
        Html(app::remote::page().to_html()),
    )
}

async fn state(State(state): State<DisplayState>) -> impl IntoResponse {
    let runtime = state.runtime.lock().await;
    (
        [(CACHE_CONTROL, "no-store")],
        Json(runtime.display_snapshot(Local::now().date_naive())),
    )
}

async fn command(State(state): State<DisplayState>, Form(command): Form<Command>) -> Response {
    // An accepted mode save must finish even if the initiating phone disconnects.
    match tokio::spawn(async move {
        let mut runtime = state.runtime.lock().await;
        let active = runtime.config.display_mode;
        match command.action {
            Action::Calendar | Action::Agenda | Action::Toggle => {
                let mode = match command.action {
                    Action::Calendar => DisplayMode::Calendar,
                    Action::Agenda => DisplayMode::Agenda,
                    _ => active.other(),
                };
                if mode != active {
                    runtime.save(settings::Change::DisplayMode(mode)).await?;
                }
            }
            action => runtime.navigation.navigate(action, Instant::now()),
        }
        Ok::<_, (StatusCode, &'static str)>(runtime.display_snapshot(Local::now().date_naive()))
    })
    .await
    {
        Ok(Ok(snapshot)) => ([(CACHE_CONTROL, "no-store")], Json(snapshot)).into_response(),
        Ok(Err((status, _))) => status.into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn chore_state(State(state): State<DisplayState>) -> Response {
    let runtime = state.runtime.lock().await;
    match runtime.store.chores.data.view(Local::now().date_naive()) {
        Some(view) => ([(CACHE_CONTROL, "no-store")], Json(view)).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn chore_command(
    State(state): State<DisplayState>,
    Form(command): Form<chores::Command>,
) -> Response {
    // Keep an accepted occurrence edit and its ledger entry together even if a client disconnects.
    let result = tokio::spawn(async move {
        let mut runtime = state.runtime.lock().await;
        let now = Local::now();
        let mut store = (*runtime.store.chores).clone();
        if let Err(message) = store.data.act(command, now) {
            return (StatusCode::CONFLICT, [(CACHE_CONTROL, "no-store")], Json(serde_json::json!({
                "message": message, "household": runtime.store.chores.data.view(now.date_naive()),
            }))).into_response();
        }
        if runtime.save_chores(store).await.is_err() {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
        (
            [(CACHE_CONTROL, "no-store")],
            Json(serde_json::json!({
                "household": runtime.store.chores.data.view(now.date_naive()),
            })),
        )
            .into_response()
    })
    .await;
    result.unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}
