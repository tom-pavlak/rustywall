use std::{collections::HashMap, num::NonZeroU32, time::Duration};

use axum::{
    Form, Router,
    extract::State,
    http::{
        HeaderMap, HeaderValue, StatusCode,
        header::{CACHE_CONTROL, COOKIE, ETAG, IF_MATCH, RETRY_AFTER, SET_COOKIE},
        uri::Authority,
    },
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use leptos::prelude::RenderHtml;
use ring::pbkdf2;
use serde::{Deserialize, Serialize};
use tokio::{task::spawn_blocking, time::Instant};

use crate::{DisplayState, Runtime, app, chores, remote, save_failure};

const EDITORS: &str = "/remote/household";
const SESSION_LENGTH: Duration = Duration::from_secs(15 * 60);
const ATTEMPT_WINDOW: Duration = Duration::from_secs(60);
const MAX_ATTEMPTS: u8 = 5;
const HASH_ROUNDS: NonZeroU32 = NonZeroU32::new(600_000).unwrap();

type Failure = (StatusCode, &'static str);

#[derive(Clone, Deserialize, PartialEq, Eq, Serialize)]
pub struct ParentPin {
    salt: [u8; 16],
    hash: [u8; 32],
}

impl ParentPin {
    fn new(value: &str) -> Result<Self, Failure> {
        let mut salt = [0; 16];
        getrandom::fill(&mut salt).map_err(|_| save_failure())?;
        let mut hash = [0; 32];
        pbkdf2::derive(
            pbkdf2::PBKDF2_HMAC_SHA256,
            HASH_ROUNDS,
            &salt,
            value.as_bytes(),
            &mut hash,
        );
        Ok(Self { salt, hash })
    }

    fn verify(&self, value: &str) -> bool {
        pbkdf2::verify(
            pbkdf2::PBKDF2_HMAC_SHA256,
            HASH_ROUNDS,
            &self.salt,
            value.as_bytes(),
            &self.hash,
        )
        .is_ok()
    }
}

fn valid_pin(value: &str) -> bool {
    (4..=8).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_digit())
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum SettingsAction {
    Options,
    SetPin,
    RemovePin,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsForm {
    action: SettingsAction,
    enable: Option<String>,
    earn_stars: Option<String>,
    enable_rewards: Option<String>,
    #[serde(default)]
    pin: String,
}

pub async fn save_settings(state: DisplayState, form: SettingsForm) -> Result<(), Failure> {
    tokio::spawn(async move {
        let pin = match form.action {
            SettingsAction::SetPin => {
                if !valid_pin(&form.pin) {
                    return Err((
                        StatusCode::UNPROCESSABLE_ENTITY,
                        "Enter a PIN of 4 to 8 digits.",
                    ));
                }
                Some(
                    spawn_blocking(move || ParentPin::new(&form.pin))
                        .await
                        .map_err(|_| save_failure())??,
                )
            }
            _ => None,
        };
        let mut runtime = state.runtime.lock().await;
        let mut store = (*runtime.store.chores).clone();
        match form.action {
            SettingsAction::Options => store.data.set_options(
                form.enable.is_some(),
                form.earn_stars.is_some(),
                form.enable_rewards.is_some(),
            ),
            SettingsAction::SetPin | SettingsAction::RemovePin => store.data.parent_pin = pin,
        }
        runtime.save_chores(store).await
    })
    .await
    .map_err(|_| save_failure())?
}

struct Session {
    origin: (&'static str, Authority),
    expires: Instant,
}

#[derive(Default)]
pub struct Sessions {
    active: HashMap<String, Session>,
    attempts: Option<(Instant, u8)>,
}

impl Sessions {
    fn revoke(&mut self, token: &str, origin: &(&str, Authority)) {
        if self
            .active
            .get(token)
            .is_some_and(|session| &session.origin == origin)
        {
            self.active.remove(token);
        }
    }

    fn attempt(&mut self, now: Instant) -> Result<(), Duration> {
        let (until, count) = self.attempts.get_or_insert((now + ATTEMPT_WINDOW, 0));
        if now >= *until {
            (*until, *count) = (now + ATTEMPT_WINDOW, 0);
        }
        if *count >= MAX_ATTEMPTS {
            return Err(*until - now);
        }
        *count += 1;
        Ok(())
    }
}

pub fn routes() -> Router<DisplayState> {
    Router::new()
        .route(EDITORS, get(editors).post(save_editor))
        .route("/remote/household/rewards", post(save_rewards))
        .route("/remote/household/unlock", post(unlock))
        .route("/remote/household/lock", post(lock))
        .route_layer(axum::middleware::from_fn(no_store))
}

async fn no_store(request: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn cookie_name(scheme: &str) -> &'static str {
    if scheme == "https" {
        "__Secure-rustywall-parent"
    } else {
        "rustywall-parent-local"
    }
}

fn session_token<'a>(headers: &'a HeaderMap, scheme: &str) -> Option<&'a str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|pair| {
            let (name, value) = pair.trim().split_once('=')?;
            (name == cookie_name(scheme)).then_some(value)
        })
}

fn cookie(scheme: &str, token: &str, age: Duration) -> String {
    let name = cookie_name(scheme);
    let secure = if scheme == "https" { "; Secure" } else { "" };
    format!(
        "{name}={token}; Path={EDITORS}{secure}; HttpOnly; SameSite=Strict; Max-Age={}",
        age.as_secs()
    )
}

fn seconds(duration: Duration) -> String {
    (duration.as_secs() + u64::from(duration.subsec_nanos() != 0)).to_string()
}

fn authorize(runtime: &Runtime, headers: &HeaderMap) -> Result<Option<Duration>, Failure> {
    if !runtime.store.chores.data.enabled {
        return Err((StatusCode::NOT_FOUND, "Chores are disabled."));
    }
    if runtime.store.chores.data.parent_pin.is_none() {
        return Ok(None);
    }
    let Some(origin) = remote::allowed_origin(headers) else {
        return Err((StatusCode::FORBIDDEN, "Open the local or HTTPS remote."));
    };
    let remaining = session_token(headers, origin.0)
        .and_then(|token| runtime.parent.active.get(token))
        .filter(|session| session.origin == origin)
        .and_then(|session| session.expires.checked_duration_since(Instant::now()))
        .filter(|remaining| !remaining.is_zero());
    remaining.map(Some).ok_or((
        StatusCode::UNAUTHORIZED,
        "Enter the parent PIN to manage chores.",
    ))
}

fn editor_page(household: &chores::Household, remaining: Option<Duration>) -> Response {
    let mut response = (
        [(ETAG, household.editor_tag())],
        Html(app::chores::editors(household).to_html()),
    )
        .into_response();
    if let Some(remaining) = remaining {
        response.headers_mut().insert(
            "x-parent-session-seconds",
            seconds(remaining).parse().unwrap(),
        );
    }
    response
}

async fn editors(State(state): State<DisplayState>, headers: HeaderMap) -> Response {
    let runtime = state.runtime.lock().await;
    match authorize(&runtime, &headers) {
        Ok(remaining) => editor_page(&runtime.store.chores.data, remaining),
        Err(error) => error.into_response(),
    }
}

async fn save_editor(
    State(state): State<DisplayState>,
    headers: HeaderMap,
    Form(form): Form<chores::Admin>,
) -> Response {
    edit_household(state, headers, |data| data.administer(form)).await
}

async fn save_rewards(
    State(state): State<DisplayState>,
    headers: HeaderMap,
    Form(form): Form<crate::rewards::Admin>,
) -> Response {
    edit_household(state, headers, |data| {
        data.administer_rewards(form, chrono::Utc::now())
    })
    .await
}

async fn edit_household(
    state: DisplayState,
    headers: HeaderMap,
    edit: impl FnOnce(&mut chores::Household) -> Result<(), &'static str> + Send + 'static,
) -> Response {
    // Authorization and the revision check cover the same edit that is persisted.
    let result = tokio::spawn(async move {
        let mut runtime = state.runtime.lock().await;
        let remaining = authorize(&runtime, &headers)?;
        let mut store = (*runtime.store.chores).clone();
        if !headers
            .get(IF_MATCH)
            .is_some_and(|tag| tag == &store.data.editor_tag())
        {
            return Err((
                StatusCode::PRECONDITION_FAILED,
                "The household changed. Reload the editors before saving.",
            ));
        }
        edit(&mut store.data).map_err(|message| (StatusCode::UNPROCESSABLE_ENTITY, message))?;
        let started = Instant::now();
        runtime.save_chores(store).await?;
        let remaining = remaining.map(|duration| duration.saturating_sub(started.elapsed()));
        Ok(editor_page(&runtime.store.chores.data, remaining))
    })
    .await;
    match result {
        Ok(Ok(response)) => response,
        Ok(Err(error)) => error.into_response(),
        Err(_) => save_failure().into_response(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UnlockForm {
    pin: String,
}

async fn unlock(
    State(state): State<DisplayState>,
    headers: HeaderMap,
    Form(form): Form<UnlockForm>,
) -> Response {
    // The remote accepts HTTP only on loopback, including local SSH forwards.
    let Some(origin) = remote::allowed_origin(&headers) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let pin = {
        let mut runtime = state.runtime.lock().await;
        if !runtime.store.chores.data.enabled {
            return (StatusCode::NOT_FOUND, "Chores are disabled.").into_response();
        }
        let Some(pin) = runtime.store.chores.data.parent_pin.clone() else {
            return editor_page(&runtime.store.chores.data, None);
        };
        // Shared across clients so switching browsers or IPs cannot bypass the limit.
        if let Err(wait) = runtime.parent.attempt(Instant::now()) {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                [(RETRY_AFTER, seconds(wait))],
                "Too many attempts. Wait a minute and try again.",
            )
                .into_response();
        }
        pin
    };
    let candidate = pin.clone();
    let matches = spawn_blocking(move || valid_pin(&form.pin) && candidate.verify(&form.pin)).await;
    match matches {
        Ok(true) => {}
        Ok(false) => return (StatusCode::UNAUTHORIZED, "Incorrect parent PIN.").into_response(),
        Err(_) => return save_failure().into_response(),
    }
    let mut runtime = state.runtime.lock().await;
    if !runtime.store.chores.data.enabled
        || runtime.store.chores.data.parent_pin.as_ref() != Some(&pin)
    {
        return (
            StatusCode::CONFLICT,
            "Household settings changed. Open Manage again.",
        )
            .into_response();
    }
    let mut bytes = [0; 32];
    if getrandom::fill(&mut bytes).is_err() {
        return save_failure().into_response();
    }
    let token = URL_SAFE_NO_PAD.encode(bytes);
    let now = Instant::now();
    runtime
        .parent
        .active
        .retain(|_, session| session.expires > now);
    let scheme = origin.0;
    if let Some(old) = session_token(&headers, scheme) {
        runtime.parent.revoke(old, &origin);
    }
    runtime.parent.active.insert(
        token.clone(),
        Session {
            origin,
            expires: now + SESSION_LENGTH,
        },
    );
    let mut response = editor_page(&runtime.store.chores.data, Some(SESSION_LENGTH));
    response.headers_mut().insert(
        SET_COOKIE,
        cookie(scheme, &token, SESSION_LENGTH).parse().unwrap(),
    );
    response
}

async fn lock(State(state): State<DisplayState>, headers: HeaderMap) -> Response {
    let Some(origin) = remote::allowed_origin(&headers) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if let Some(token) = session_token(&headers, origin.0) {
        let mut runtime = state.runtime.lock().await;
        runtime.parent.revoke(token, &origin);
    }
    (
        StatusCode::NO_CONTENT,
        [(SET_COOKIE, cookie(origin.0, "", Duration::ZERO))],
    )
        .into_response()
}
