//! Accounts for lb-server: verifies Supabase JWTs and serves per-user profile, playlists,
//! recently played and library.
//!
//! JWT verification picks the key by the token's own header:
//!   * HS256        -> SUPABASE_JWT_SECRET (legacy projects)
//!   * ES256/RS256  -> the project's JWKS at {SUPABASE_URL}/auth/v1/.well-known/jwks.json
//!
//! Every query is scoped by user_id in code. lb-server connects as `postgres`, which bypasses
//! row-level security, so keep that scoping on any query you add.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::{
    async_trait,
    extract::{FromRequestParts, Path, State},
    http::{header, request::Parts, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use jsonwebtoken::{decode, decode_header, jwk::JwkSet, Algorithm, DecodingKey, Validation};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgPool;
use tokio::sync::RwLock;
use uuid::Uuid;

const RECENT_MAX: i64 = 50;

// ---------- downloader hooks ----------

#[async_trait]
pub trait Downloads: Send + Sync + 'static {
    /// Start (or reuse) the download. Returns "downloading" | "ready".
    async fn start(&self, youtube_id: &str) -> Result<String, String>;
    /// youtube_id -> (status, bytes) for whatever is on disk / in flight.
    async fn status(&self, youtube_ids: &[String]) -> HashMap<String, (String, i64)>;
    /// Remove the audio file. Only called once nobody has the song saved any more.
    async fn delete_files(&self, youtube_id: &str);
    /// Metadata lookup, used when a saved song isn't in `tracks` yet.
    async fn resolve(&self, youtube_id: &str) -> Result<TrackIn, String>;
}

// ---------- state + key handling ----------

struct Keys {
    jwks_url: String,
    hs: Option<Arc<DecodingKey>>,
    http: reqwest::Client,
    cache: RwLock<HashMap<String, Arc<DecodingKey>>>,
    last_fetch: std::sync::Mutex<Option<Instant>>,
}

impl Keys {
    /// Re-download the JWKS, at most once every 30 s (so junk `kid`s can't hammer Supabase).
    async fn refresh(&self) {
        {
            let mut last = self.last_fetch.lock().unwrap();
            if (*last).map_or(false, |t| t.elapsed() < Duration::from_secs(30)) {
                return;
            }
            *last = Some(Instant::now());
        }
        let resp = match self.http.get(&self.jwks_url).send().await {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                eprintln!("jwks: HTTP {}", r.status());
                return;
            }
            Err(e) => {
                eprintln!("jwks fetch failed: {e}");
                return;
            }
        };
        let set: JwkSet = match resp.json().await {
            Ok(s) => s,
            Err(e) => {
                eprintln!("jwks parse failed: {e}");
                return;
            }
        };
        let mut map = HashMap::new();
        for jwk in &set.keys {
            if let Some(kid) = &jwk.common.key_id {
                if let Ok(key) = DecodingKey::from_jwk(jwk) {
                    map.insert(kid.clone(), Arc::new(key));
                }
            }
        }
        *self.cache.write().await = map;
    }

    async fn key_for(&self, kid: &str) -> Option<Arc<DecodingKey>> {
        if let Some(k) = self.cache.read().await.get(kid) {
            return Some(k.clone());
        }
        self.refresh().await;
        self.cache.read().await.get(kid).cloned()
    }
}

#[derive(Clone)]
pub struct AccountsState {
    db: PgPool,
    keys: Arc<Keys>,
    downloads: Arc<dyn Downloads>,
}

impl AccountsState {
    /// `supabase_url`: https://<ref>.supabase.co (used for the JWKS).
    /// `hs_secret`: the legacy JWT secret, or None on projects with asymmetric signing keys.
    pub fn new(
        db: PgPool,
        supabase_url: &str,
        hs_secret: Option<&str>,
        downloads: Arc<dyn Downloads>,
    ) -> Self {
        let keys = Keys {
            jwks_url: format!(
                "{}/auth/v1/.well-known/jwks.json",
                supabase_url.trim_end_matches('/')
            ),
            hs: hs_secret.map(|s| Arc::new(DecodingKey::from_secret(s.as_bytes()))),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .build()
                .expect("http client"),
            cache: RwLock::new(HashMap::new()),
            last_fetch: std::sync::Mutex::new(None),
        };
        Self {
            db,
            keys: Arc::new(keys),
            downloads,
        }
    }
}

// ---------- errors ----------

pub enum ApiError {
    Unauthorized,
    NotFound,
    BadRequest(String),
    Internal(String),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (code, msg) = match self {
            ApiError::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized".to_string()),
            ApiError::NotFound => (StatusCode::NOT_FOUND, "not found".to_string()),
            ApiError::BadRequest(m) => (StatusCode::BAD_REQUEST, m),
            ApiError::Internal(m) => (StatusCode::INTERNAL_SERVER_ERROR, m),
        };
        // `{ "error": ... }` is what lb-net's ErrorBody expects.
        (code, Json(json!({ "error": msg }))).into_response()
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        eprintln!("db error: {e}");
        ApiError::Internal("database error".into())
    }
}

// ---------- auth extractor ----------

pub struct AuthUser {
    pub id: Uuid,
    pub email: String,
    pub meta: serde_json::Value,
}

impl AuthUser {
    fn meta_str(&self, k: &str) -> Option<String> {
        self.meta
            .get(k)
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    }
}

#[derive(Deserialize)]
struct Claims {
    sub: String,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    user_metadata: serde_json::Value,
}

#[async_trait]
impl FromRequestParts<AccountsState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AccountsState,
    ) -> Result<Self, ApiError> {
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or(ApiError::Unauthorized)?;

        let header = decode_header(token).map_err(|_| ApiError::Unauthorized)?;
        let key: Arc<DecodingKey> = match header.alg {
            Algorithm::HS256 => state.keys.hs.clone().ok_or(ApiError::Unauthorized)?,
            Algorithm::ES256 | Algorithm::RS256 => {
                let kid = header.kid.ok_or(ApiError::Unauthorized)?;
                state
                    .keys
                    .key_for(&kid)
                    .await
                    .ok_or(ApiError::Unauthorized)?
            }
            _ => return Err(ApiError::Unauthorized),
        };

        let mut v = Validation::new(header.alg);
        v.set_audience(&["authenticated"]);
        let data = decode::<Claims>(token, &key, &v).map_err(|_| ApiError::Unauthorized)?;
        let id = Uuid::parse_str(&data.claims.sub).map_err(|_| ApiError::Unauthorized)?;
        Ok(AuthUser {
            id,
            email: data.claims.email.unwrap_or_default(),
            meta: data.claims.user_metadata,
        })
    }
}

// ---------- shared types ----------

#[derive(sqlx::FromRow)]
struct TrackRow {
    youtube_id: String,
    name: String,
    artist: String,
    duration_secs: i32,
    cover: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TrackOut {
    id: String,
    youtube_id: String,
    name: String,
    artist: String,
    duration_secs: i32,
    cover: String,
    stream_url: String,
}

impl From<TrackRow> for TrackOut {
    fn from(t: TrackRow) -> Self {
        TrackOut {
            id: format!("yt_{}", t.youtube_id),
            stream_url: format!("/api/stream/{}", t.youtube_id),
            youtube_id: t.youtube_id,
            name: t.name,
            artist: t.artist,
            duration_secs: t.duration_secs,
            cover: t.cover,
        }
    }
}

/// Track metadata sent by the client (the `id` / `streamUrl` fields are ignored).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackIn {
    pub youtube_id: String,
    pub name: String,
    pub artist: String,
    #[serde(default)]
    pub duration_secs: u32,
    #[serde(default)]
    pub cover: String,
}

pub fn valid_yt(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn validate(t: &TrackIn) -> Result<(), ApiError> {
    let bad = |m: &str| Err(ApiError::BadRequest(m.into()));
    if !valid_yt(&t.youtube_id) {
        return bad("invalid youtubeId");
    }
    if t.name.is_empty() || t.name.len() > 300 || t.artist.len() > 300 {
        return bad("invalid name or artist");
    }
    if !(t.cover.is_empty() || t.cover.starts_with("https://")) || t.cover.len() > 500 {
        return bad("invalid cover");
    }
    Ok(())
}

/// Stores metadata the first time a video is seen. Never overwrites: otherwise any user could
/// change what everyone else sees for that video.
pub async fn cache_track(db: &PgPool, t: &TrackIn) -> Result<(), sqlx::Error> {
    sqlx::query(
        "insert into tracks (youtube_id, name, artist, duration_secs, cover)
         values ($1, $2, $3, $4, $5) on conflict (youtube_id) do nothing",
    )
    .bind(&t.youtube_id)
    .bind(&t.name)
    .bind(&t.artist)
    .bind(t.duration_secs.min(i32::MAX as u32) as i32)
    .bind(&t.cover)
    .execute(db)
    .await?;
    Ok(())
}

/// Call from search / resolve / import handlers so results are on file before they're saved.
pub async fn cache_tracks(db: &PgPool, tracks: &[TrackIn]) {
    for t in tracks {
        if validate(t).is_ok() {
            if let Err(e) = cache_track(db, t).await {
                eprintln!("cache_track: {e}");
            }
        }
    }
}

fn ok() -> Json<serde_json::Value> {
    Json(json!({ "ok": true }))
}

// ---------- profile ----------

#[derive(sqlx::FromRow)]
struct ProfileRow {
    username: String,
    display_name: String,
    avatar_url: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProfileOut {
    id: Uuid,
    username: String,
    display_name: String,
    email: String,
    avatar_url: Option<String>,
}

async fn me(State(s): State<AccountsState>, user: AuthUser) -> Result<Json<ProfileOut>, ApiError> {
    let load = || {
        // coalesce: rows created by the web app may have no username / display_name yet.
        sqlx::query_as::<_, ProfileRow>(
            "select coalesce(username, '') as username,
                    coalesce(display_name, '') as display_name,
                    avatar_url
             from profiles where id = $1",
        )
        .bind(user.id)
        .fetch_optional(&s.db)
    };

    let mut row = load().await?;
    if row.is_none() {
        // First sign-in: create the profile from what Google / the sign-up gave us.
        let local: String = user
            .email
            .split('@')
            .next()
            .unwrap_or("")
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect::<String>()
            .to_lowercase();
        let local = if local.is_empty() { "user".to_string() } else { local };
        let suffix: String = user.id.simple().to_string().chars().take(4).collect();
        let display = user
            .meta_str("full_name")
            .or_else(|| user.meta_str("name"))
            .unwrap_or_else(|| local.clone());
        let avatar = user.meta_str("avatar_url").or_else(|| user.meta_str("picture"));

        // Plain name first; if somebody has it, add a short suffix.
        for username in [local.clone(), format!("{local}-{suffix}")] {
            let r = sqlx::query(
                "insert into profiles (id, username, display_name, avatar_url)
                 values ($1, $2, $3, $4) on conflict do nothing",
            )
            .bind(user.id)
            .bind(&username)
            .bind(&display)
            .bind(&avatar)
            .execute(&s.db)
            .await?;
            if r.rows_affected() == 1 {
                break;
            }
        }
        row = load().await?;
    }
    let row = row.ok_or_else(|| ApiError::Internal("couldn't create profile".into()))?;
    Ok(Json(ProfileOut {
        id: user.id,
        username: row.username,
        display_name: row.display_name,
        email: user.email.clone(),
        avatar_url: row
            .avatar_url
            .or_else(|| user.meta_str("avatar_url").or_else(|| user.meta_str("picture"))),
    }))
}

// ---------- playlists ----------

#[derive(sqlx::FromRow)]
struct PlaylistRow {
    id: Uuid,
    name: String,
}

#[derive(Serialize)]
struct PlaylistOut {
    id: Uuid,
    name: String,
    tracks: Vec<TrackOut>,
}

async fn owns_playlist(db: &PgPool, id: Uuid, user: Uuid) -> Result<(), ApiError> {
    let found: Option<(Uuid,)> =
        sqlx::query_as("select id from playlists where id = $1 and user_id = $2")
            .bind(id)
            .bind(user)
            .fetch_optional(db)
            .await?;
    found.map(|_| ()).ok_or(ApiError::NotFound)
}

async fn list_playlists(
    State(s): State<AccountsState>,
    user: AuthUser,
) -> Result<Json<serde_json::Value>, ApiError> {
    let pls: Vec<PlaylistRow> =
        sqlx::query_as("select id, name from playlists where user_id = $1 order by created_at")
            .bind(user.id)
            .fetch_all(&s.db)
            .await?;

    let ids: Vec<Uuid> = pls.iter().map(|p| p.id).collect();
    let rows: Vec<(Uuid, String, String, String, i32, String)> = sqlx::query_as(
        "select pt.playlist_id, t.youtube_id, t.name, t.artist, t.duration_secs, t.cover
         from playlist_tracks pt join tracks t using (youtube_id)
         where pt.playlist_id = any($1) order by pt.added_at",
    )
    .bind(&ids)
    .fetch_all(&s.db)
    .await?;

    let mut by_pl: HashMap<Uuid, Vec<TrackOut>> = HashMap::new();
    for (pid, youtube_id, name, artist, duration_secs, cover) in rows {
        by_pl.entry(pid).or_default().push(
            TrackRow {
                youtube_id,
                name,
                artist,
                duration_secs,
                cover,
            }
            .into(),
        );
    }
    let playlists: Vec<PlaylistOut> = pls
        .into_iter()
        .map(|p| PlaylistOut {
            tracks: by_pl.remove(&p.id).unwrap_or_default(),
            id: p.id,
            name: p.name,
        })
        .collect();
    Ok(Json(json!({ "playlists": playlists })))
}

#[derive(Deserialize)]
struct NewPlaylist {
    name: String,
}

async fn create_playlist(
    State(s): State<AccountsState>,
    user: AuthUser,
    Json(body): Json<NewPlaylist>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let name = body.name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(ApiError::BadRequest("name must be 1-100 characters".into()));
    }
    let row: PlaylistRow =
        sqlx::query_as("insert into playlists (user_id, name) values ($1, $2) returning id, name")
            .bind(user.id)
            .bind(name)
            .fetch_one(&s.db)
            .await?;
    Ok(Json(json!({
        "playlist": PlaylistOut { id: row.id, name: row.name, tracks: vec![] }
    })))
}

async fn delete_playlist(
    State(s): State<AccountsState>,
    Path(id): Path<Uuid>,
    user: AuthUser,
) -> Result<Json<serde_json::Value>, ApiError> {
    let r = sqlx::query("delete from playlists where id = $1 and user_id = $2")
        .bind(id)
        .bind(user.id)
        .execute(&s.db)
        .await?;
    if r.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    Ok(ok())
}

async fn add_song(
    State(s): State<AccountsState>,
    Path(id): Path<Uuid>,
    user: AuthUser,
    Json(track): Json<TrackIn>,
) -> Result<Json<serde_json::Value>, ApiError> {
    owns_playlist(&s.db, id, user.id).await?;
    validate(&track)?;
    cache_track(&s.db, &track).await?;
    sqlx::query(
        "insert into playlist_tracks (playlist_id, youtube_id) values ($1, $2)
         on conflict do nothing",
    )
    .bind(id)
    .bind(&track.youtube_id)
    .execute(&s.db)
    .await?;
    Ok(ok())
}

async fn remove_song(
    State(s): State<AccountsState>,
    Path((id, youtube_id)): Path<(Uuid, String)>,
    user: AuthUser,
) -> Result<Json<serde_json::Value>, ApiError> {
    owns_playlist(&s.db, id, user.id).await?;
    sqlx::query("delete from playlist_tracks where playlist_id = $1 and youtube_id = $2")
        .bind(id)
        .bind(&youtube_id)
        .execute(&s.db)
        .await?;
    Ok(ok())
}

// ---------- recently played ----------

async fn recent_list(
    State(s): State<AccountsState>,
    user: AuthUser,
) -> Result<Json<serde_json::Value>, ApiError> {
    let rows: Vec<TrackRow> = sqlx::query_as(
        "select t.youtube_id, t.name, t.artist, t.duration_secs, t.cover
         from recent_plays r join tracks t using (youtube_id)
         where r.user_id = $1 order by r.played_at desc limit $2",
    )
    .bind(user.id)
    .bind(RECENT_MAX)
    .fetch_all(&s.db)
    .await?;
    let songs: Vec<TrackOut> = rows.into_iter().map(TrackOut::from).collect();
    Ok(Json(json!({ "songs": songs })))
}

async fn recent_record(
    State(s): State<AccountsState>,
    user: AuthUser,
    Json(track): Json<TrackIn>,
) -> Result<Json<serde_json::Value>, ApiError> {
    validate(&track)?;
    cache_track(&s.db, &track).await?;
    sqlx::query(
        "insert into recent_plays (user_id, youtube_id) values ($1, $2)
         on conflict (user_id, youtube_id) do update set played_at = now()",
    )
    .bind(user.id)
    .bind(&track.youtube_id)
    .execute(&s.db)
    .await?;
    // Keep only the newest RECENT_MAX.
    sqlx::query(
        "delete from recent_plays where user_id = $1 and youtube_id not in (
             select youtube_id from recent_plays where user_id = $1
             order by played_at desc limit $2)",
    )
    .bind(user.id)
    .bind(RECENT_MAX)
    .execute(&s.db)
    .await?;
    Ok(ok())
}

async fn recent_clear(
    State(s): State<AccountsState>,
    user: AuthUser,
) -> Result<Json<serde_json::Value>, ApiError> {
    sqlx::query("delete from recent_plays where user_id = $1")
        .bind(user.id)
        .execute(&s.db)
        .await?;
    Ok(ok())
}

// ---------- library (per user; audio files stay shared) ----------

async fn library_list(
    State(s): State<AccountsState>,
    user: AuthUser,
) -> Result<Json<serde_json::Value>, ApiError> {
    let rows: Vec<(String, String, String, i32, String, i64)> = sqlx::query_as(
        "select t.youtube_id, t.name, t.artist, t.duration_secs, t.cover,
                extract(epoch from l.saved_at)::bigint
         from user_library l join tracks t using (youtube_id)
         where l.user_id = $1 order by l.saved_at desc",
    )
    .bind(user.id)
    .fetch_all(&s.db)
    .await?;

    let ids: Vec<String> = rows.iter().map(|r| r.0.clone()).collect();
    let status = s.downloads.status(&ids).await;
    let songs: Vec<serde_json::Value> = rows
        .into_iter()
        .map(|(youtube_id, name, artist, duration_secs, cover, saved_at)| {
            let (st, bytes) = status
                .get(&youtube_id)
                .cloned()
                .unwrap_or_else(|| ("error".to_string(), 0));
            json!({
                "id": format!("yt_{youtube_id}"),
                "youtubeId": youtube_id,
                "name": name,
                "artist": artist,
                "durationSecs": duration_secs,
                "cover": cover,
                "bytes": bytes,
                "status": st,
                "savedAt": saved_at,
                "streamUrl": format!("/api/stream/{youtube_id}"),
            })
        })
        .collect();
    Ok(Json(json!({ "songs": songs })))
}

/// POST /api/download/:youtube_id. Saves to this user's library and starts the download.
async fn library_add(
    State(s): State<AccountsState>,
    Path(youtube_id): Path<String>,
    user: AuthUser,
) -> Result<Json<serde_json::Value>, ApiError> {
    if !valid_yt(&youtube_id) {
        return Err(ApiError::BadRequest("invalid youtubeId".into()));
    }
    let known: Option<(String,)> =
        sqlx::query_as("select youtube_id from tracks where youtube_id = $1")
            .bind(&youtube_id)
            .fetch_optional(&s.db)
            .await?;
    if known.is_none() {
        let t = s
            .downloads
            .resolve(&youtube_id)
            .await
            .map_err(ApiError::BadRequest)?;
        validate(&t)?;
        cache_track(&s.db, &t).await?;
    }
    sqlx::query(
        "insert into user_library (user_id, youtube_id) values ($1, $2) on conflict do nothing",
    )
    .bind(user.id)
    .bind(&youtube_id)
    .execute(&s.db)
    .await?;
    let status = s
        .downloads
        .start(&youtube_id)
        .await
        .map_err(ApiError::Internal)?;
    Ok(Json(json!({ "status": status })))
}

async fn library_remove(
    State(s): State<AccountsState>,
    Path(youtube_id): Path<String>,
    user: AuthUser,
) -> Result<Json<serde_json::Value>, ApiError> {
    if !valid_yt(&youtube_id) {
        return Err(ApiError::BadRequest("invalid youtubeId".into()));
    }
    sqlx::query("delete from user_library where user_id = $1 and youtube_id = $2")
        .bind(user.id)
        .bind(&youtube_id)
        .execute(&s.db)
        .await?;
    let still_used: (bool,) =
        sqlx::query_as("select exists(select 1 from user_library where youtube_id = $1)")
            .bind(&youtube_id)
            .fetch_one(&s.db)
            .await?;
    if !still_used.0 {
        s.downloads.delete_files(&youtube_id).await;
    }
    Ok(ok())
}

// ---------- router ----------

pub fn routes(state: AccountsState) -> Router {
    Router::new()
        .route("/api/me", get(me))
        .route("/api/playlists", get(list_playlists).post(create_playlist))
        .route("/api/playlists/:id", delete(delete_playlist))
        .route("/api/playlists/:id/songs", post(add_song))
        .route("/api/playlists/:id/songs/:youtube_id", delete(remove_song))
        .route(
            "/api/recent",
            get(recent_list).post(recent_record).delete(recent_clear),
        )
        .route("/api/library", get(library_list))
        .route("/api/library/:youtube_id", delete(library_remove))
        .route("/api/download/:youtube_id", post(library_add))
        .with_state(state)
}