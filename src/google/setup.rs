use std::time::Instant;

use axum::{
    Form,
    extract::{Query, State},
    http::{
        HeaderMap, HeaderValue, StatusCode,
        header::{CACHE_CONTROL, COOKIE, HOST, REFERRER_POLICY, SET_COOKIE},
    },
    response::{IntoResponse, Redirect, Response},
};
use serde::Deserialize;

use crate::{
    DisplayState, SettingsQuery,
    app::settings::Feedback,
    render_settings, same_origin,
    settings::{Change, Section},
};

use super::oauth::{self, CALLBACK_PATH, DesktopClient, Error, Pending};

const COOKIE_NAME: &str = "rustywall_google_sign_in";
const CONNECTED: &str = "/settings?saved=google&google_calendars=true#google-calendars";

#[derive(Default)]
pub struct SignIn {
    pending: Option<Pending>,
    exchanging: Option<String>,
}

impl SignIn {
    fn start(&mut self, pending: Pending) {
        self.pending = Some(pending);
        self.exchanging = None;
    }

    fn take(&mut self, state: &str, browser: &str) -> Result<Pending, Error> {
        if !self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.matches(state, browser, Instant::now()))
        {
            return Err(Error::Attempt);
        }
        let pending = self.pending.take().expect("matched a pending sign-in");
        self.exchanging = Some(state.to_owned());
        Ok(pending)
    }

    fn finish(&mut self, state: &str) -> bool {
        if self.exchanging.as_deref() != Some(state) {
            return false;
        }
        self.exchanging = None;
        true
    }
}

#[derive(Deserialize)]
pub struct CredentialsForm {
    client_id: String,
    client_secret: String,
}

pub async fn connect(
    State(state): State<DisplayState>,
    headers: HeaderMap,
    Form(form): Form<CredentialsForm>,
) -> Response {
    if !same_origin(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !on_loopback(&headers) {
        return connect_error(
            &state,
            "Start Google sign-in at http://127.0.0.1:3030/settings on the RustyWall host.",
        )
        .await;
    }

    let mut runtime = state.runtime.lock().await;
    let desktop_client = match &runtime.config.google.oauth {
        Some(connection)
            if form.client_id.trim().is_empty() && form.client_secret.trim().is_empty() =>
        {
            Ok(connection.desktop_client.clone())
        }
        _ => DesktopClient::parse(&form.client_id, &form.client_secret),
    };
    let (pending, url) = match desktop_client.and_then(Pending::start) {
        Ok(sign_in) => sign_in,
        Err(message) => {
            drop(runtime);
            return connect_error(&state, message).await;
        }
    };
    let cookie = cookie(pending.browser(), 600);
    runtime.google_sign_in.start(pending);
    redirect(url.as_str(), Some(cookie))
}

async fn connect_error(state: &DisplayState, message: &'static str) -> Response {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        render_settings(
            state,
            SettingsQuery::default(),
            Default::default(),
            Some(Feedback {
                section: Section::Google,
                message,
                error: true,
            }),
        )
        .await,
    )
        .into_response()
}

#[derive(Deserialize)]
pub struct Callback {
    state: Option<String>,
    code: Option<String>,
    error: Option<String>,
}

pub async fn callback(
    State(state): State<DisplayState>,
    headers: HeaderMap,
    Query(query): Query<Callback>,
) -> Response {
    if !on_loopback(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let (Some(nonce), Some(browser)) = (&query.state, browser_cookie(&headers)) else {
        return redirect(Error::Attempt.redirect(), None);
    };
    let result = state
        .runtime
        .lock()
        .await
        .google_sign_in
        .take(nonce, browser);
    let pending = match result {
        Ok(pending) => pending,
        Err(error) => return redirect(error.redirect(), None),
    };
    let nonce = nonce.clone();
    let outcome = tokio::spawn(async move {
        let result = match query {
            Callback {
                error: Some(error), ..
            } if error == "access_denied" => Err(Error::Cancelled),
            Callback {
                error: None,
                code: Some(code),
                ..
            } if !code.is_empty() => pending.exchange(&code).await,
            _ => Err(Error::Response),
        };
        let mut runtime = state.runtime.lock().await;
        if !runtime.google_sign_in.finish(nonce.as_str()) {
            return Err(Error::Attempt);
        }
        runtime
            .save(Change::ConnectGoogle(result?))
            .await
            .map_err(|_| Error::Save)
    })
    .await
    .unwrap_or(Err(Error::Save));

    let clear_cookie = (outcome != Err(Error::Attempt)).then(|| cookie("", 0));
    redirect(
        outcome.map_or_else(Error::redirect, |()| CONNECTED),
        clear_cookie,
    )
}

fn on_loopback(headers: &HeaderMap) -> bool {
    headers
        .get(HOST)
        .is_some_and(|host| host == oauth::LOOPBACK_HOST)
}

fn browser_cookie(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find_map(|(name, value)| (name == COOKIE_NAME).then_some(value))
}

fn cookie(value: &str, max_age: u16) -> HeaderValue {
    // A loopback HTTP callback needs the cookie on Google's top-level GET redirect.
    HeaderValue::from_str(&format!(
        "{COOKIE_NAME}={value}; Path={CALLBACK_PATH}; HttpOnly; SameSite=Lax; Max-Age={max_age}"
    ))
    .expect("generated Google sign-in cookie contains only URL-safe characters")
}

fn redirect(url: &str, cookie: Option<HeaderValue>) -> Response {
    let mut response = Redirect::to(url).into_response();
    let headers = response.headers_mut();
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    if let Some(cookie) = cookie {
        headers.insert(SET_COOKIE, cookie);
    }
    response
}
