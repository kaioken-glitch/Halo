//! Supabase auth for the desktop app.
//!
//! * Email + password: GoTrue REST (`/auth/v1/token?grant_type=password`, `/auth/v1/signup`).
//! * Google: browser + PKCE + loopback redirect on 127.0.0.1:53682. Add
//!   `http://127.0.0.1:53682/cb` to Supabase > Authentication > URL Configuration > Redirect URLs.
//! * Only the refresh token goes in the OS keychain. (Windows Credential Manager caps a secret at
//!   about 2.5 KB, which a Supabase access token + user blob can exceed.) The access token lives in
//!   memory and is re-minted from the refresh token on demand.
//!
//! Needs: base64 0.22, sha2 0.10, rand 0.8, url 2, open 5, keyring 3
//! (features windows-native, apple-native, sync-secret-service), serde(derive), serde_json,
//! tokio (net, io-util, time, sync).

use std::collections::HashMap;
use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::distributions::Alphanumeric;
use rand::Rng;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::NetError;

pub const LOOPBACK_PORT: u16 = 53682;

// ---------- config ----------

#[derive(Clone, Debug)]
pub struct SupabaseCfg {
    pub url: String,
    pub anon_key: String,
}

impl SupabaseCfg {
    /// `SUPABASE_URL` and `SUPABASE_ANON_KEY` at runtime, or baked in at build time.
    /// (The anon key is public by design; it is safe to ship in the app.)
    pub fn from_env() -> Option<Self> {
        let url = std::env::var("SUPABASE_URL")
            .ok()
            .or_else(|| option_env!("SUPABASE_URL").map(str::to_string))?;
        let anon_key = std::env::var("SUPABASE_ANON_KEY")
            .ok()
            .or_else(|| option_env!("SUPABASE_ANON_KEY").map(str::to_string))?;
        Some(Self {
            url: url.trim_end_matches('/').to_string(),
            anon_key,
        })
    }

    fn endpoint(&self, path: &str) -> String {
        format!("{}/auth/v1{path}", self.url)
    }
}

// ---------- session ----------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AuthUser {
    pub id: String,
    pub email: String,
    pub display_name: Option<String>,
    pub avatar_url: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Session {
    pub access_token: String,
    pub refresh_token: String,
    /// Unix seconds.
    pub expires_at: i64,
    pub user: AuthUser,
}

impl Session {
    /// A session restored from the keychain: no access token yet, so the first request refreshes.
    pub fn from_refresh_token(refresh_token: String) -> Self {
        Self {
            access_token: String::new(),
            refresh_token,
            expires_at: 0,
            user: AuthUser::default(),
        }
    }
}

// Tokens must never end up in logs.
impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session")
            .field("user", &self.user.email)
            .finish_non_exhaustive()
    }
}

pub fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// ---------- keychain (refresh token only) ----------

const SERVICE: &str = "liquidbars-halo";
const ACCOUNT: &str = "refresh-token";

fn entry() -> Option<keyring::Entry> {
    keyring::Entry::new(SERVICE, ACCOUNT).ok()
}

pub fn load_refresh_token() -> Option<String> {
    entry()?.get_password().ok().filter(|s| !s.is_empty())
}

pub fn save_refresh_token(token: &str) {
    if let Some(e) = entry() {
        if let Err(err) = e.set_password(token) {
            eprintln!("couldn't store session in the keychain: {err}");
        }
    }
}

pub fn clear_refresh_token() {
    if let Some(e) = entry() {
        let _ = e.delete_credential();
    }
}

// ---------- wire types ----------

#[derive(Deserialize)]
struct TokenResp {
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_in: Option<i64>,
    expires_at: Option<i64>,
    user: Option<UserResp>,
}

#[derive(Deserialize)]
struct UserResp {
    id: String,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    user_metadata: serde_json::Value,
}

impl TokenResp {
    /// `None` when Supabase accepted the request but issued no session
    /// (sign-up that needs email confirmation).
    fn into_session(self) -> Option<Session> {
        let access_token = self.access_token?;
        let refresh_token = self.refresh_token?;
        let expires_at = self
            .expires_at
            .unwrap_or_else(|| now_secs() + self.expires_in.unwrap_or(3600));
        let user = self.user.map(|u| {
            let meta = |k: &str| {
                u.user_metadata
                    .get(k)
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
            };
            AuthUser {
                id: u.id.clone(),
                email: u.email.clone().unwrap_or_default(),
                display_name: meta("full_name").or_else(|| meta("name")),
                avatar_url: meta("avatar_url").or_else(|| meta("picture")),
            }
        });
        Some(Session {
            access_token,
            refresh_token,
            expires_at,
            user: user.unwrap_or_default(),
        })
    }
}

#[derive(Deserialize, Default)]
struct AuthErr {
    error_description: Option<String>,
    msg: Option<String>,
    message: Option<String>,
    error: Option<String>,
}

struct AuthFail {
    status: u16,
    msg: String,
}

impl From<reqwest::Error> for AuthFail {
    fn from(e: reqwest::Error) -> Self {
        AuthFail {
            status: 0,
            msg: NetError::from(e).0,
        }
    }
}

impl From<AuthFail> for NetError {
    fn from(f: AuthFail) -> Self {
        NetError(f.msg)
    }
}

async fn post(
    cfg: &SupabaseCfg,
    http: &reqwest::Client,
    path: &str,
    body: serde_json::Value,
) -> Result<TokenResp, AuthFail> {
    let resp = http
        .post(cfg.endpoint(path))
        .header("apikey", &cfg.anon_key)
        .json(&body)
        .send()
        .await?;
    let status = resp.status();
    let bytes = resp.bytes().await?;
    if !status.is_success() {
        let e: AuthErr = serde_json::from_slice(&bytes).unwrap_or_default();
        let msg = e
            .error_description
            .or(e.msg)
            .or(e.message)
            .or(e.error)
            .unwrap_or_else(|| format!("HTTP {status}"));
        return Err(AuthFail {
            status: status.as_u16(),
            msg,
        });
    }
    serde_json::from_slice(&bytes).map_err(|e| AuthFail {
        status: 0,
        msg: format!("bad response: {e}"),
    })
}

fn no_session() -> NetError {
    NetError("unexpected response from the auth server".into())
}

// ---------- flows ----------

pub async fn sign_in_password(
    cfg: &SupabaseCfg,
    http: &reqwest::Client,
    email: &str,
    password: &str,
) -> Result<Session, NetError> {
    let r = post(
        cfg,
        http,
        "/token?grant_type=password",
        json!({ "email": email, "password": password }),
    )
    .await?;
    r.into_session().ok_or_else(no_session)
}

/// `Ok(None)`: account created but the email must be confirmed before signing in.
pub async fn sign_up(
    cfg: &SupabaseCfg,
    http: &reqwest::Client,
    email: &str,
    password: &str,
) -> Result<Option<Session>, NetError> {
    let r = post(
        cfg,
        http,
        "/signup",
        json!({ "email": email, "password": password }),
    )
    .await?;
    Ok(r.into_session())
}

/// A rejected refresh token comes back as "401 ..." so callers can tell it from a network error.
pub async fn refresh(
    cfg: &SupabaseCfg,
    http: &reqwest::Client,
    refresh_token: &str,
) -> Result<Session, NetError> {
    let r = post(
        cfg,
        http,
        "/token?grant_type=refresh_token",
        json!({ "refresh_token": refresh_token }),
    )
    .await
    .map_err(|f| {
        if (400..500).contains(&f.status) {
            NetError("401 session expired, please sign in again".into())
        } else {
            NetError(f.msg)
        }
    })?;
    r.into_session().ok_or_else(no_session)
}

/// Opens the system browser for Google, catches the redirect on a loopback port, and exchanges
/// the PKCE code for a session.
pub async fn sign_in_google(
    cfg: &SupabaseCfg,
    http: &reqwest::Client,
) -> Result<Session, NetError> {
    let verifier: String = rand::thread_rng()
        .sample_iter(&Alphanumeric)
        .take(64)
        .map(char::from)
        .collect();
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let redirect = format!("http://127.0.0.1:{LOOPBACK_PORT}/cb");

    let listener = TcpListener::bind(("127.0.0.1", LOOPBACK_PORT))
        .await
        .map_err(|e| NetError(format!("can't listen on port {LOOPBACK_PORT}: {e}")))?;

    let mut url = url::Url::parse(&cfg.endpoint("/authorize"))
        .map_err(|e| NetError(format!("bad SUPABASE_URL: {e}")))?;
    url.query_pairs_mut()
        .append_pair("provider", "google")
        .append_pair("redirect_to", &redirect)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "s256");
    open::that(url.as_str())
        .map_err(|e| NetError(format!("couldn't open the browser: {e}")))?;

    let code = tokio::time::timeout(Duration::from_secs(180), wait_for_code(&listener))
        .await
        .map_err(|_| NetError("sign-in timed out".into()))??;
    drop(listener);

    let r = post(
        cfg,
        http,
        "/token?grant_type=pkce",
        json!({ "auth_code": code, "code_verifier": verifier }),
    )
    .await?;
    r.into_session().ok_or_else(no_session)
}

async fn wait_for_code(listener: &TcpListener) -> Result<String, NetError> {
    let io = |e: std::io::Error| NetError(e.to_string());
    loop {
        let (mut sock, _) = listener.accept().await.map_err(io)?;
        let mut buf = vec![0u8; 8192];
        let n = sock.read(&mut buf).await.map_err(io)?;
        let req = String::from_utf8_lossy(&buf[..n]);
        let path = req
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .unwrap_or("/");
        let Ok(u) = url::Url::parse(&format!("http://127.0.0.1{path}")) else {
            continue;
        };
        if u.path() != "/cb" {
            // favicon and friends
            let _ = respond(&mut sock, 404, "Not found").await;
            continue;
        }
        let q: HashMap<String, String> = u.query_pairs().into_owned().collect();
        if let Some(code) = q.get("code") {
            let _ = respond(
                &mut sock,
                200,
                "<h2 style='font-family:sans-serif'>Signed in. You can close this tab and go back to the app.</h2>",
            )
            .await;
            return Ok(code.clone());
        }
        let msg = q
            .get("error_description")
            .or_else(|| q.get("error"))
            .cloned()
            .unwrap_or_else(|| "sign-in was cancelled".into());
        let _ = respond(
            &mut sock,
            200,
            "<h2 style='font-family:sans-serif'>Sign-in failed. You can close this tab.</h2>",
        )
        .await;
        return Err(NetError(msg));
    }
}

async fn respond(sock: &mut tokio::net::TcpStream, status: u16, body: &str) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status} OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    sock.write_all(head.as_bytes()).await?;
    sock.write_all(body.as_bytes()).await?;
    sock.shutdown().await
}
