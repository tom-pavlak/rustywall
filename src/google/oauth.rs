use std::{
    fmt,
    future::Future,
    time::{Duration, Instant},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::{Client, StatusCode, Url, redirect::Policy};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;

use crate::refresh::NETWORK_RETRY_DELAY;

const AUTHORIZE: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN: &str = "https://oauth2.googleapis.com/token";
pub const LOOPBACK_HOST: &str = "127.0.0.1:3030";
pub const CALLBACK_PATH: &str = "/settings/google/callback";
const REDIRECT: &str = "http://127.0.0.1:3030/settings/google/callback";
const SCOPE: &str = "https://www.googleapis.com/auth/calendar.readonly";
const SIGN_IN_TTL: Duration = Duration::from_secs(600);

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct DesktopClient {
    pub client_id: String,
    pub client_secret: String,
}

impl DesktopClient {
    pub fn parse(id: &str, secret: &str) -> Result<Self, &'static str> {
        let id = id.trim();
        let secret = secret.trim();
        let prefix = id
            .strip_suffix(".apps.googleusercontent.com")
            .unwrap_or_default();
        if prefix.is_empty()
            || id.len() > 256
            || !prefix
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return Err("Enter the Client ID from your Google Desktop app credentials.");
        }
        if !valid_secret(secret) || secret.len() > 512 {
            return Err("Enter the client secret from the same Google Desktop app.");
        }
        Ok(Self {
            client_id: id.into(),
            client_secret: secret.into(),
        })
    }
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Connection {
    pub desktop_client: DesktopClient,
    pub refresh_token: String,
}

pub struct Pending {
    desktop_client: DesktopClient,
    state: String,
    browser: String,
    verifier: String,
    until: Instant,
}

impl Pending {
    pub fn start(desktop_client: DesktopClient) -> Result<(Self, Url), &'static str> {
        let pending = Self {
            desktop_client,
            state: nonce()?,
            browser: nonce()?,
            verifier: nonce()?,
            until: Instant::now() + SIGN_IN_TTL,
        };
        let mut url = Url::parse(AUTHORIZE).expect("fixed Google authorization URL");
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(pending.verifier.as_bytes()));
        url.query_pairs_mut()
            .append_pair("client_id", &pending.desktop_client.client_id)
            .append_pair("redirect_uri", REDIRECT)
            .append_pair("response_type", "code")
            .append_pair("scope", SCOPE)
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent")
            .append_pair("state", pending.state())
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256");
        Ok((pending, url))
    }

    pub fn state(&self) -> &str {
        &self.state
    }

    pub fn browser(&self) -> &str {
        &self.browser
    }

    pub fn matches(&self, state: &str, browser: &str, now: Instant) -> bool {
        state == self.state && browser == self.browser && now < self.until
    }

    pub async fn exchange(self, code: &str) -> Result<Connection, Error> {
        let client = http_client().map_err(|_| Error::Transport)?;
        let response = request(
            &client,
            &[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", REDIRECT),
                ("code_verifier", &self.verifier),
                ("client_id", &self.desktop_client.client_id),
                ("client_secret", &self.desktop_client.client_secret),
            ],
        )
        .await?;
        let refresh_token = response
            .refresh_token
            .filter(|token| valid_secret(token))
            .ok_or(Error::MissingRefreshToken)?;
        Ok(Connection {
            desktop_client: self.desktop_client,
            refresh_token,
        })
    }
}

fn nonce() -> Result<String, &'static str> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| "Could not start a secure Google sign-in.")?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub(super) fn http_client() -> Result<Client, reqwest::Error> {
    Client::builder()
        .https_only(true)
        .redirect(Policy::none())
        .timeout(Duration::from_secs(20))
        .build()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Error {
    Transport,
    Client,
    Grant,
    MissingRefreshToken,
    Scope,
    Response,
    Cancelled,
    Attempt,
    Save,
}

impl Error {
    pub fn message(self) -> &'static str {
        match self {
            Self::Transport => "Could not reach Google to authorize or refresh Calendar access.",
            Self::Client => {
                "Google rejected the Desktop app credentials. Check the Client ID and client secret."
            }
            Self::Grant => "Google sign-in expired or was revoked. Reconnect Google in Settings.",
            Self::MissingRefreshToken => {
                "Google did not provide a refresh token. Reconnect and allow Calendar access."
            }
            Self::Scope => {
                "Google did not grant read-only Calendar access. Reconnect and allow that permission."
            }
            Self::Response => "Google returned an unexpected sign-in response.",
            Self::Cancelled => "Google sign-in was cancelled. Connect Google to try again.",
            Self::Attempt => {
                "This Google sign-in expired or belongs to a different browser. Start a new sign-in."
            }
            Self::Save => "Could not save the Google connection. Try connecting again.",
        }
    }

    pub fn redirect(self) -> &'static str {
        match self {
            Self::Transport => "/settings?google_error=transport#calendars",
            Self::Client => "/settings?google_error=client#calendars",
            Self::Grant => "/settings?google_error=grant#calendars",
            Self::MissingRefreshToken => "/settings?google_error=missing_refresh_token#calendars",
            Self::Scope => "/settings?google_error=scope#calendars",
            Self::Response => "/settings?google_error=response#calendars",
            Self::Cancelled => "/settings?google_error=cancelled#calendars",
            Self::Attempt => "/settings?google_error=attempt#calendars",
            Self::Save => "/settings?google_error=save#calendars",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.message())
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: u64,
    refresh_token: Option<String>,
    scope: Option<String>,
}

impl TokenResponse {
    fn validate(self) -> Result<Self, Error> {
        if self
            .scope
            .as_deref()
            .is_some_and(|scopes| !scopes.split_whitespace().any(|scope| scope == SCOPE))
        {
            return Err(Error::Scope);
        }
        if !valid_secret(&self.access_token) || self.expires_in == 0 {
            return Err(Error::Response);
        }
        Ok(self)
    }
}

fn valid_secret(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_graphic())
}

async fn request(client: &Client, form: &[(&str, &str)]) -> Result<TokenResponse, Error> {
    let response = client
        .post(TOKEN)
        .form(form)
        .send()
        .await
        .map_err(|error| {
            eprintln!(
                "RustyWall: Google OAuth request failed ({:?}).",
                error.without_url()
            );
            Error::Transport
        })?;
    let status = response.status();
    if !status.is_success() {
        #[derive(Deserialize)]
        struct TokenError {
            error: String,
        }
        let body = response.json::<TokenError>().await.ok();
        return Err(match body.as_ref().map(|body| body.error.as_str()) {
            Some("invalid_client" | "unauthorized_client") => Error::Client,
            Some("invalid_grant") => Error::Grant,
            _ if status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS => {
                eprintln!("RustyWall: Google OAuth endpoint returned HTTP {status}.");
                Error::Transport
            }
            _ => Error::Response,
        });
    }
    response
        .json::<TokenResponse>()
        .await
        .map_err(|_| Error::Response)?
        .validate()
}

pub(super) struct Refresh {
    connection: Connection,
    cache: Mutex<Cache>,
}

#[derive(Default)]
struct Cache {
    token: Option<AccessToken>,
    failure: Option<(Error, Instant)>,
}

struct AccessToken {
    value: String,
    refresh_at: Instant,
    expires_at: Instant,
}

impl Refresh {
    pub(super) fn new(connection: Connection) -> Self {
        Self {
            connection,
            cache: Mutex::new(Cache::default()),
        }
    }

    pub(super) async fn token(&self, client: &Client) -> Result<String, Error> {
        self.cached_token(async {
            request(
                client,
                &[
                    ("grant_type", "refresh_token"),
                    ("refresh_token", &self.connection.refresh_token),
                    ("client_id", &self.connection.desktop_client.client_id),
                    (
                        "client_secret",
                        &self.connection.desktop_client.client_secret,
                    ),
                ],
            )
            .await
        })
        .await
    }

    async fn cached_token(
        &self,
        refresh: impl Future<Output = Result<TokenResponse, Error>>,
    ) -> Result<String, Error> {
        let mut cache = self.cache.lock().await;
        let now = Instant::now();
        if let Some(token) = &cache.token
            && now < token.refresh_at
        {
            return Ok(token.value.clone());
        }
        if let Some((error, retry_at)) = cache.failure
            && now < retry_at
        {
            return cache.unexpired_token(now).ok_or(error);
        }
        match refresh.await {
            Ok(response) => {
                let lifetime = Duration::from_secs(response.expires_in.min(86_400));
                let margin = (lifetime / 4).min(Duration::from_secs(60));
                let expires_at = Instant::now() + lifetime;
                cache.token = Some(AccessToken {
                    value: response.access_token.clone(),
                    refresh_at: expires_at - margin,
                    expires_at,
                });
                cache.failure = None;
                Ok(response.access_token)
            }
            Err(error) => {
                let now = Instant::now();
                cache.failure = Some((error, now + NETWORK_RETRY_DELAY));
                cache.unexpired_token(now).ok_or(error)
            }
        }
    }

    pub(super) async fn invalidate(&self, rejected: &str) {
        let mut cache = self.cache.lock().await;
        if cache
            .token
            .as_ref()
            .is_some_and(|token| token.value == rejected)
        {
            cache.token = None;
        }
    }
}

impl Cache {
    fn unexpired_token(&self, now: Instant) -> Option<String> {
        self.token
            .as_ref()
            .filter(|token| now < token.expires_at)
            .map(|token| token.value.clone())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn desktop_client() -> DesktopClient {
        DesktopClient::parse(
            "example-id.apps.googleusercontent.com",
            "fixture-client-secret",
        )
        .unwrap()
    }

    fn response(value: &str) -> TokenResponse {
        TokenResponse {
            access_token: value.into(),
            expires_in: 3600,
            refresh_token: None,
            scope: Some(SCOPE.into()),
        }
    }

    #[test]
    fn sign_in_uses_read_only_scope_pkce_and_expiring_browser_state() {
        let (pending, url) = Pending::start(desktop_client()).unwrap();
        let params: std::collections::BTreeMap<_, _> = url.query_pairs().collect();
        assert_eq!(params["redirect_uri"], REDIRECT);
        assert_eq!(params["scope"], SCOPE);
        assert_eq!(params["access_type"], "offline");
        assert_eq!(params["code_challenge_method"], "S256");
        let expected = URL_SAFE_NO_PAD.encode(Sha256::digest(pending.verifier.as_bytes()));
        assert_eq!(params["code_challenge"], expected);
        assert_eq!(params["state"], pending.state());
        assert!(!url.as_str().contains("fixture-client-secret"));
        assert!(!url.as_str().contains(pending.browser()));
        assert!(!url.as_str().contains(&pending.verifier));

        let now = Instant::now();
        assert!(pending.matches(pending.state(), pending.browser(), now));
        assert!(!pending.matches("wrong-state", pending.browser(), now));
        assert!(!pending.matches(pending.state(), "wrong-cookie", now));
        assert!(!pending.matches(pending.state(), pending.browser(), pending.until));
    }

    #[test]
    fn rejects_a_token_missing_the_calendar_scope() {
        let token = TokenResponse {
            scope: Some("openid".into()),
            ..response("fixture")
        };
        assert!(matches!(token.validate(), Err(Error::Scope)));
    }

    #[tokio::test]
    async fn shares_one_renewal_across_requests_and_retries_a_rejected_token() {
        let refresh = Refresh::new(Connection {
            desktop_client: desktop_client(),
            refresh_token: "fixture-refresh-token".into(),
        });
        let calls = AtomicUsize::new(0);
        let fetch = || async {
            calls.fetch_add(1, Ordering::Relaxed);
            tokio::task::yield_now().await;
            Ok(response("first"))
        };
        let (a, b) = tokio::join!(refresh.cached_token(fetch()), refresh.cached_token(fetch()));
        assert_eq!(a.unwrap(), "first");
        assert_eq!(b.unwrap(), "first");
        assert_eq!(calls.load(Ordering::Relaxed), 1);

        refresh.invalidate("first").await;
        let renewed = refresh
            .cached_token(async { Ok(response("renewed")) })
            .await
            .unwrap();
        assert_eq!(renewed, "renewed");
        refresh.invalidate("first").await;
        let reused = refresh
            .cached_token(async { panic!("an older request must not discard a renewed token") })
            .await
            .unwrap();
        assert_eq!(reused, "renewed");
    }

    #[tokio::test]
    async fn transient_refresh_failure_keeps_an_unexpired_token_and_backs_off() {
        let refresh = Refresh::new(Connection {
            desktop_client: desktop_client(),
            refresh_token: "fixture-refresh-token".into(),
        });
        refresh
            .cached_token(async { Ok(response("still-valid")) })
            .await
            .unwrap();
        refresh
            .cache
            .lock()
            .await
            .token
            .as_mut()
            .unwrap()
            .refresh_at = Instant::now();
        let fallback = refresh
            .cached_token(async { Err(Error::Transport) })
            .await
            .unwrap();
        assert_eq!(fallback, "still-valid");
        let cached = refresh
            .cached_token(async { panic!("retry should back off") })
            .await
            .unwrap();
        assert_eq!(cached, "still-valid");

        refresh.invalidate("still-valid").await;
        let failed = refresh
            .cached_token(async { panic!("retry should still back off") })
            .await;
        assert_eq!(failed, Err(Error::Transport));
    }
}
