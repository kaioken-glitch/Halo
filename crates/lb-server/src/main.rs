#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! lb-server: yt-dlp backed audio service + Supabase-authenticated accounts for the desktop app.
//!
//! Public endpoints (no sign-in; fine on localhost, add signed URLs before exposing):
//!   GET    /health
//!   GET    /api/search?q=&limit=          search YouTube, quality-filtered
//!   GET    /api/resolve/:id               track metadata
//!   GET    /api/stream/:id                audio bytes (Range supported). Downloads through yt-dlp
//!                                         into a size-capped cache on first use, then serves from disk
//!   POST   /api/prefetch/:id              warm the stream cache in the background (one at a time)
//!   GET    /api/playlist/:id              import a YouTube playlist (no filtering)
//!
//! Signed-in endpoints live in accounts.rs (Bearer <Supabase access token>):
//!   GET /api/me, /api/playlists..., /api/recent, GET /api/library,
//!   DELETE /api/library/:id, POST /api/download/:id
//!
//! Env (a `.env` next to the exe is loaded first): DATABASE_URL (Supabase Postgres, session pooler),
//!      SUPABASE_URL, SUPABASE_JWT_SECRET (only for legacy HS256 projects),
//!      YT_DLP (binary; default: yt-dlp.exe next to this exe, then ./yt-dlp.exe, then PATH),
//!      LB_DATA (default: <exe dir>/data in release, ./data in debug),
//!      LB_ADDR (override bind address; else uses PORT on 0.0.0.0, or 127.0.0.1:3001),
//!      LB_STREAM_CAP_MB (default 1024),
//!      LB_DENO (full path to deno.exe, optional), LB_COOKIES (cookies.txt path, optional)
//!
//! Release builds have no console: logs go to lb-server.log and panics to lb-server-crash.log,
//! both next to the exe.

mod accounts;

use std::{
    collections::{HashMap, HashSet},
    net::SocketAddr,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant, UNIX_EPOCH},
};

use accounts::{AccountsState, Downloads, TrackIn};
use anyhow::{anyhow, Context, Result};
use axum::{
    async_trait,
    extract::{Path, Query, Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use tokio::{
    process::Command,
    sync::{watch, Mutex, Semaphore},
};
use tower::ServiceExt;
use tower_http::{cors::CorsLayer, services::ServeFile, trace::TraceLayer};

const RESOLVE_TTL: Duration = Duration::from_secs(60 * 60);
/// AAC only: Symphonia (the desktop decoder) has no Opus support.
const AUDIO_FORMAT: &str = "bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]";
/// Only one background prefetch at a time, so a burst of requests can't hammer YouTube.
static PREFETCH_GATE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

// ---------- process setup ----------

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(|p| p.to_path_buf())
}

/// Release builds have no console, so panics would vanish. Write them next to the exe.
fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        // Hosted (Render etc.): stderr is what shows up in the dashboard.
        eprintln!("PANIC: {info}");
        if let Some(dir) = exe_dir() {
            let _ = std::fs::write(dir.join("lb-server-crash.log"), format!("{info}"));
        }
    }));
}

/// `.env` next to the exe first, then the working directory (for `cargo run`).
fn load_env() {
    if let Some(dir) = exe_dir() {
        let _ = dotenvy::from_path(dir.join(".env"));
    }
    let _ = dotenvy::dotenv();
}

/// Logging target:
///  - Windows release build (the app has no console): lb-server.log next to the exe (reset at 5 MB).
///  - Everything else (debug builds, Linux, Docker, Render): stdout, so the host's log viewer sees it.
/// Set LB_LOG_STDOUT=1 to force stdout on Windows too.
fn init_logging() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "lb_server=info,tower_http=info".into());

    let force_stdout = std::env::var("LB_LOG_STDOUT").map(|v| v == "1").unwrap_or(false);
    let to_file = cfg!(windows) && !cfg!(debug_assertions) && !force_stdout;

    if !to_file {
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_ansi(false)
            .init();
        return;
    }

    let file = exe_dir().map(|d| d.join("lb-server.log")).and_then(|p| {
        if std::fs::metadata(&p).map(|m| m.len() > 5 * 1024 * 1024).unwrap_or(false) {
            let _ = std::fs::remove_file(&p);
        }
        std::fs::OpenOptions::new().create(true).append(true).open(p).ok()
    });

    match file {
        Some(f) => tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(f))
            .init(),
        None => tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_ansi(false)
            .init(),
    }
}

fn default_ytdlp() -> String {
    if let Some(p) = exe_dir().map(|d| d.join("yt-dlp.exe")).filter(|p| p.exists()) {
        return p.to_string_lossy().into_owned();
    }
    let local = PathBuf::from("yt-dlp.exe");
    if local.exists() {
        return local.to_string_lossy().into_owned();
    }
    "yt-dlp".into()
}

fn default_data_dir() -> PathBuf {
    if cfg!(debug_assertions) {
        return PathBuf::from("./data");
    }
    exe_dir()
        .map(|d| d.join("data"))
        .unwrap_or_else(|| PathBuf::from("./data"))
}

// ---------- state ----------

/// Result of an in-flight stream-cache download: None while running.
type Done = Option<std::result::Result<PathBuf, String>>;
type Inflight = Arc<Mutex<HashMap<String, watch::Receiver<Done>>>>;

#[derive(Clone)]
struct AppState {
    ytdlp: Arc<String>,
    /// Persisted library audio (shared between users; who owns what is in Postgres).
    cache_dir: Arc<PathBuf>,
    /// Temporary stream cache (size-capped).
    stream_dir: Arc<PathBuf>,
    stream_cap: u64,
    pool: PgPool,
    /// Video ids being downloaded into `cache_dir` right now.
    active: Arc<std::sync::Mutex<HashSet<String>>>,
    resolved: Arc<Mutex<HashMap<String, Resolved>>>,
    inflight: Inflight,
    gate: Arc<Semaphore>,
}

#[derive(Clone)]
struct Resolved {
    track: Track,
    at: Instant,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Track {
    id: String,
    youtube_id: String,
    name: String,
    artist: String,
    duration_secs: u64,
    cover: String,
    stream_url: String,
}

// ---------- errors ----------

struct AppError(StatusCode, String);

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}
impl From<anyhow::Error> for AppError {
    fn from(e: anyhow::Error) -> Self {
        tracing::warn!("{e:#}");
        AppError(StatusCode::BAD_GATEWAY, format!("{e:#}"))
    }
}
fn bad(msg: &str) -> AppError {
    AppError(StatusCode::BAD_REQUEST, msg.to_string())
}

// ---------- yt-dlp ----------

/// Where deno lives: LB_DENO env, then deno.exe next to this exe, then ./deno.exe,
/// then the winget install, then PATH.
fn deno_runtime_arg() -> String {
    if let Ok(p) = std::env::var("LB_DENO") {
        if !p.is_empty() {
            return format!("deno:{p}");
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(dir) = exe_dir() {
        candidates.push(dir.join("deno.exe"));
    }
    candidates.push(PathBuf::from("deno.exe"));
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        candidates.push(
            PathBuf::from(local)
                .join("Microsoft")
                .join("WinGet")
                .join("Packages")
                .join("DenoLand.Deno_Microsoft.Winget.Source_8wekyb3d8bbwe")
                .join("deno.exe"),
        );
    }
    for c in candidates {
        if c.exists() {
            return format!("deno:{}", c.display());
        }
    }
    "deno".to_string()
}

async fn run_ytdlp(st: &AppState, timeout_secs: u64, args: &[&str]) -> Result<Vec<u8>> {
    let _permit = st.gate.acquire().await?;
    let mut cmd = Command::new(st.ytdlp.as_str());
    // No console window flashing up for every yt-dlp call.
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    cmd.arg("--js-runtimes").arg(deno_runtime_arg());
    if let Ok(c) = std::env::var("LB_COOKIES") {
        if !c.is_empty() {
            cmd.arg("--cookies").arg(c);
        }
    }
    cmd.args(args).kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(timeout_secs), cmd.output())
        .await
        .context("yt-dlp timed out")?
        .context("could not start yt-dlp (is it installed? set YT_DLP)")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        tracing::warn!("yt-dlp stderr:\n{err}");
        let last = err
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("failed");
        return Err(anyhow!("yt-dlp: {last}"));
    }
    Ok(out.stdout)
}

fn valid_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
fn valid_playlist_id(id: &str) -> bool {
    (10..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

// ---------- track helpers ----------

fn clean_title(title: &str) -> String {
    const TAGS: [&str; 12] = [
        "(official audio)",
        "(official video)",
        "(official music video)",
        "(official lyric video)",
        "(lyric video)",
        "(lyrics)",
        "(audio)",
        "(hd)",
        "(4k)",
        "[official audio]",
        "[official video]",
        "[official music video]",
    ];
    let mut s = title.to_string();
    for tag in TAGS {
        loop {
            let lower = s.to_ascii_lowercase();
            match lower.find(tag) {
                Some(i) => s.replace_range(i..i + tag.len(), ""),
                None => break,
            }
        }
    }
    let t = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() {
        title.to_string()
    } else {
        t
    }
}

fn clean_artist(channel: &str) -> String {
    channel
        .trim()
        .trim_end_matches(" - Topic")
        .trim()
        .to_string()
}

fn make_track(vid: &str, title: &str, channel: &str, secs: u64) -> Track {
    Track {
        id: format!("yt_{vid}"),
        youtube_id: vid.to_string(),
        name: clean_title(title),
        artist: clean_artist(channel),
        duration_secs: secs,
        cover: format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg"),
        stream_url: format!("/api/stream/{vid}"),
    }
}

fn track_from_entry(e: &Value) -> Option<Track> {
    let vid = e["id"].as_str()?;
    if !valid_video_id(vid) {
        return None;
    }
    let title = e["title"].as_str()?;
    if title == "[Deleted video]" || title == "[Private video]" {
        return None;
    }
    let channel = e["channel"]
        .as_str()
        .or_else(|| e["uploader"].as_str())
        .unwrap_or("YouTube");
    let secs = e["duration"].as_f64().unwrap_or(0.0).max(0.0) as u64;
    Some(make_track(vid, title, channel, secs))
}

fn to_in(t: &Track) -> TrackIn {
    TrackIn {
        youtube_id: t.youtube_id.clone(),
        name: t.name.clone(),
        artist: t.artist.clone(),
        duration_secs: t.duration_secs.min(u32::MAX as u64) as u32,
        cover: t.cover.clone(),
    }
}

/// Put track metadata on file in Postgres (in the background) so saving / playing it later works.
fn remember(st: &AppState, tracks: &[Track]) {
    let pool = st.pool.clone();
    let list: Vec<TrackIn> = tracks.iter().map(to_in).collect();
    tokio::spawn(async move {
        accounts::cache_tracks(&pool, &list).await;
    });
}

/// Port of the web app's isSingleTrack(): drops mixes, compilations, Shorts, lyric farms.
fn is_single_track(raw_title: &str, channel: &str, secs: u64) -> bool {
    const MIX: [&str; 44] = [
        "playlist",
        " mix",
        "mixed by",
        "megamix",
        "nonstop",
        "non-stop",
        "back to back",
        "continuous",
        "extended set",
        "dj set",
        "mashup",
        "medley",
        "compilation",
        "collection",
        "full album",
        "album mix",
        "full ep",
        "mixtape",
        "best of",
        "greatest hits",
        "top 10",
        "top 20",
        "top 50",
        "1 hour",
        "2 hour",
        "3 hour",
        "hour mix",
        "hours of",
        "reaction",
        "interview",
        "behind the scenes",
        "karaoke",
        "sing along",
        "cover version",
        "instrumental version",
        "piano cover",
        "guitar cover",
        "slowed",
        "sped up",
        "nightcore",
        "8d audio",
        "bass boosted",
        "#shorts",
        "lyric video",
    ];
    const BAD_CHANNEL: [&str; 14] = [
        "auto-generated",
        "shorts",
        "repost",
        "lyrics channel",
        "lyric world",
        "lyrics hub",
        "music lyrics",
        "song lyrics",
        "fan channel",
        "fan made",
        "fanmade",
        "nightcore",
        "karaoke",
        "backing tracks",
    ];
    let title = raw_title.to_lowercase();
    let channel = channel.to_lowercase();
    if MIX.iter().any(|k| title.contains(k)) || BAD_CHANNEL.iter().any(|k| channel.contains(k)) {
        return false;
    }
    if secs > 0 && !(62..=720).contains(&secs) {
        return false;
    }
    let letters: Vec<char> = raw_title
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .collect();
    if letters.len() > 10 {
        let upper = letters.iter().filter(|c| c.is_ascii_uppercase()).count();
        if upper as f64 / letters.len() as f64 > 0.7 && !raw_title.contains(" - ") {
            return false;
        }
    }
    true
}

// ---------- resolve (metadata) ----------

async fn resolve(st: &AppState, id: &str) -> Result<Resolved> {
    if let Some(r) = st.resolved.lock().await.get(id) {
        if r.at.elapsed() < RESOLVE_TTL {
            return Ok(r.clone());
        }
    }
    let page = format!("https://www.youtube.com/watch?v={id}");
    // -f makes this fail early (clearly) when a video has no AAC stream.
    let out = run_ytdlp(
        st,
        45,
        &[
            "-j",
            "--no-playlist",
            "--no-warnings",
            "-f",
            AUDIO_FORMAT,
            &page,
        ],
    )
    .await?;
    let v: Value = serde_json::from_slice(&out).context("bad yt-dlp json")?;
    let title = v["track"]
        .as_str()
        .or_else(|| v["title"].as_str())
        .unwrap_or("Unknown");
    let artist = v["artist"]
        .as_str()
        .or_else(|| v["channel"].as_str())
        .or_else(|| v["uploader"].as_str())
        .unwrap_or("YouTube");
    let secs = v["duration"].as_f64().unwrap_or(0.0).max(0.0) as u64;
    let r = Resolved {
        track: make_track(id, title, artist, secs),
        at: Instant::now(),
    };
    st.resolved.lock().await.insert(id.to_string(), r.clone());
    Ok(r)
}

// ---------- file cache ----------

/// A finished download for `id` in `dir` (yt-dlp renames .part files only when complete).
async fn find_file(dir: &std::path::Path, id: &str) -> Result<Option<(PathBuf, u64)>> {
    let mut rd = tokio::fs::read_dir(dir).await?;
    while let Some(e) = rd.next_entry().await? {
        let p = e.path();
        let ext = p.extension().and_then(|s| s.to_str());
        if p.file_stem().and_then(|s| s.to_str()) == Some(id)
            && !matches!(ext, Some("part") | Some("ytdl"))
        {
            return Ok(Some((p, e.metadata().await?.len())));
        }
    }
    Ok(None)
}

async fn download_to(
    st: &AppState,
    dir: &std::path::Path,
    id: &str,
    timeout_secs: u64,
) -> Result<(PathBuf, u64)> {
    let template = dir.join(format!("{id}.%(ext)s"));
    let template = template
        .to_str()
        .ok_or_else(|| anyhow!("non-utf8 cache path"))?
        .to_string();
    let url = format!("https://www.youtube.com/watch?v={id}");
    tracing::info!("downloading {id}");
    run_ytdlp(
        st,
        timeout_secs,
        &[
            "--no-playlist",
            "--no-warnings",
            "--concurrent-fragments",
            "4",
            "-f",
            AUDIO_FORMAT,
            "-o",
            &template,
            &url,
        ],
    )
    .await?;
    find_file(dir, id)
        .await?
        .ok_or_else(|| anyhow!("downloaded file not found"))
}

/// Evict the oldest cached files until the directory fits under `cap` bytes.
async fn prune(dir: &std::path::Path, cap: u64, keep: &str) {
    let Ok(mut rd) = tokio::fs::read_dir(dir).await else {
        return;
    };
    let mut files = Vec::new();
    let mut total = 0u64;
    while let Ok(Some(e)) = rd.next_entry().await {
        let Ok(meta) = e.metadata().await else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        total += meta.len();
        files.push((meta.modified().unwrap_or(UNIX_EPOCH), meta.len(), e.path()));
    }
    files.sort_by_key(|f| f.0);
    for (_, len, path) in files {
        if total <= cap {
            break;
        }
        if path.file_stem().and_then(|s| s.to_str()) == Some(keep) {
            continue;
        }
        if tokio::fs::remove_file(&path).await.is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

/// A persisted (library) copy of `id`, if one is on disk.
async fn downloaded_path(st: &AppState, id: &str) -> Option<PathBuf> {
    find_file(st.cache_dir.as_path(), id)
        .await
        .ok()
        .flatten()
        .map(|(p, _)| p)
}

/// Path of a complete local copy of `id`, downloading it first if needed.
/// Concurrent callers for the same id share one download.
async fn ensure_cached(st: &AppState, id: &str) -> Result<PathBuf> {
    if let Some(p) = downloaded_path(st, id).await {
        return Ok(p);
    }
    if let Some((p, _)) = find_file(&st.stream_dir, id).await? {
        return Ok(p);
    }
    let mut rx = {
        let mut map = st.inflight.lock().await;
        if let Some(rx) = map.get(id) {
            rx.clone()
        } else {
            let (tx, rx) = watch::channel::<Done>(None);
            map.insert(id.to_string(), rx.clone());
            let st2 = st.clone();
            let id2 = id.to_string();
            tokio::spawn(async move {
                let res = download_to(&st2, st2.stream_dir.as_path(), &id2, 180)
                    .await
                    .map(|(p, _)| p)
                    .map_err(|e| format!("{e:#}"));
                if res.is_ok() {
                    prune(st2.stream_dir.as_path(), st2.stream_cap, &id2).await;
                }
                st2.inflight.lock().await.remove(&id2);
                let _ = tx.send(Some(res));
            });
            rx
        }
    };
    loop {
        if let Some(res) = rx.borrow().clone() {
            return res.map_err(|e| anyhow!(e));
        }
        rx.changed()
            .await
            .map_err(|_| anyhow!("download task ended"))?;
    }
}

// ---------- accounts hooks ----------

#[async_trait]
impl Downloads for AppState {
    async fn start(&self, id: &str) -> Result<String, String> {
        if !valid_video_id(id) {
            return Err("invalid video id".into());
        }
        if downloaded_path(self, id).await.is_some() {
            return Ok("ready".into());
        }
        {
            let mut active = self.active.lock().unwrap();
            if !active.insert(id.to_string()) {
                return Ok("downloading".into());
            }
        }
        let st = self.clone();
        let id = id.to_string();
        tokio::spawn(async move {
            if let Err(e) = download_to(&st, st.cache_dir.as_path(), &id, 900).await {
                tracing::warn!("download {id} failed: {e:#}");
            }
            st.active.lock().unwrap().remove(&id);
        });
        Ok("downloading".into())
    }

    async fn status(&self, ids: &[String]) -> HashMap<String, (String, i64)> {
        let active = self.active.lock().unwrap().clone();
        let mut out = HashMap::new();
        for id in ids {
            let v = match find_file(self.cache_dir.as_path(), id).await {
                Ok(Some((_, bytes))) => ("ready".to_string(), bytes as i64),
                _ if active.contains(id) => ("downloading".to_string(), 0),
                _ => ("error".to_string(), 0),
            };
            out.insert(id.clone(), v);
        }
        out
    }

    async fn delete_files(&self, id: &str) {
        if !valid_video_id(id) {
            return;
        }
        if let Ok(Some((p, _))) = find_file(self.cache_dir.as_path(), id).await {
            let _ = tokio::fs::remove_file(p).await;
        }
    }

    async fn resolve(&self, id: &str) -> Result<TrackIn, String> {
        let r = resolve(self, id).await.map_err(|e| format!("{e:#}"))?;
        Ok(to_in(&r.track))
    }
}

// ---------- handlers ----------

async fn health() -> Json<Value> {
    Json(json!({ "ok": true, "service": "lb-server" }))
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
    limit: Option<usize>,
}

async fn search(
    State(st): State<AppState>,
    Query(q): Query<SearchQuery>,
) -> Result<Json<Value>, AppError> {
    let query = q.q.trim();
    if query.is_empty() || query.len() > 200 {
        return Err(bad("q must be 1-200 chars"));
    }
    let limit = q.limit.unwrap_or(20).clamp(1, 40);
    // over-fetch: the quality filter removes a lot of results
    let spec = format!("ytsearch{}:{}", (limit * 2).min(50), query);
    let out = run_ytdlp(&st, 30, &["--flat-playlist", "-J", "--no-warnings", &spec]).await?;
    let v: Value = serde_json::from_slice(&out).map_err(|e| anyhow!(e))?;
    let results: Vec<Track> = v["entries"]
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or(&[])
        .iter()
        .filter(|e| {
            is_single_track(
                e["title"].as_str().unwrap_or(""),
                e["channel"]
                    .as_str()
                    .or_else(|| e["uploader"].as_str())
                    .unwrap_or(""),
                e["duration"].as_f64().unwrap_or(0.0).max(0.0) as u64,
            )
        })
        .filter_map(track_from_entry)
        .take(limit)
        .collect();
    remember(&st, &results);
    Ok(Json(json!({ "results": results })))
}

async fn resolve_route(
    State(st): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, AppError> {
    if !valid_video_id(&id) {
        return Err(bad("invalid video id"));
    }
    let r = resolve(&st, &id).await?;
    remember(&st, std::slice::from_ref(&r.track));
    Ok(Json(json!({ "track": r.track })))
}

async fn playlist(
    State(st): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, AppError> {
    if !valid_playlist_id(&id) {
        return Err(bad("invalid playlist id"));
    }
    let url = format!("https://www.youtube.com/playlist?list={id}");
    let out = run_ytdlp(&st, 90, &["--flat-playlist", "-J", "--no-warnings", &url]).await?;
    let v: Value = serde_json::from_slice(&out).map_err(|e| anyhow!(e))?;
    let tracks: Vec<Track> = v["entries"]
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or(&[])
        .iter()
        .filter_map(track_from_entry)
        .collect();
    if tracks.is_empty() {
        return Err(AppError(
            StatusCode::NOT_FOUND,
            "playlist is empty or private".into(),
        ));
    }
    remember(&st, &tracks);
    Ok(Json(json!({
        "name": v["title"].as_str().unwrap_or("YouTube Playlist"),
        "tracks": tracks,
    })))
}

async fn stream(
    State(st): State<AppState>,
    Path(id): Path<String>,
    req: Request,
) -> Result<Response, AppError> {
    if !valid_video_id(&id) {
        return Err(bad("invalid video id"));
    }
    let path = ensure_cached(&st, &id).await?;
    // Served from disk: full Range support, so seeking is instant.
    let resp = ServeFile::new(path).oneshot(req).await.expect("infallible");
    Ok(resp.into_response())
}

async fn prefetch(
    State(st): State<AppState>,
    Path(id): Path<String>,
) -> Result<(StatusCode, Json<Value>), AppError> {
    if !valid_video_id(&id) {
        return Err(bad("invalid video id"));
    }
    tokio::spawn(async move {
        // One prefetch at a time; the rest wait their turn.
        let _slot = PREFETCH_GATE.acquire().await;
        if let Err(e) = ensure_cached(&st, &id).await {
            tracing::warn!("prefetch {id} failed: {e:#}");
        }
    });
    Ok((StatusCode::ACCEPTED, Json(json!({ "status": "queued" }))))
}

// ---------- main ----------

#[tokio::main]
async fn main() -> Result<()> {
    install_panic_hook();
    load_env();
    init_logging();

    let ytdlp = std::env::var("YT_DLP")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(default_ytdlp);
    let data = std::env::var("LB_DATA")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(default_data_dir);
    let addr: SocketAddr = if let Ok(explicit) = std::env::var("LB_ADDR") {
        explicit.parse()?
    } else if let Ok(port) = std::env::var("PORT") {
        SocketAddr::from(([0, 0, 0, 0], port.parse::<u16>()?))
    } else {
        SocketAddr::from(([127, 0, 0, 1], 3001))
    };
    let cap_mb: u64 = std::env::var("LB_STREAM_CAP_MB")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1024);

    let cache_dir = data.join("audio");
    let stream_dir = data.join("cache");
    std::fs::create_dir_all(&cache_dir)?;
    std::fs::create_dir_all(&stream_dir)?;

    // Render "Secret Files" are read-only, but yt-dlp writes the cookie jar back after each run.
    // Work from a writable copy inside the data folder.
    match std::env::var("LB_COOKIES").ok().filter(|s| !s.is_empty()) {
        Some(src) => {
            let dst = data.join("cookies.txt");
            match std::fs::copy(&src, &dst) {
                Ok(_) => {
                    std::env::set_var("LB_COOKIES", &dst);
                    tracing::info!("yt-dlp cookies: using copy at {}", dst.display());
                }
                Err(e) => tracing::warn!("yt-dlp cookies: couldn't copy {src}: {e}"),
            }
        }
        None => tracing::info!("yt-dlp cookies: none configured (LB_COOKIES not set)"),
    }
    // Leftovers from an interrupted run.
    for dir in [&cache_dir, &stream_dir] {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if matches!(
                    p.extension().and_then(|s| s.to_str()),
                    Some("part") | Some("ytdl")
                ) {
                    let _ = std::fs::remove_file(p);
                }
            }
        }
    }

    // Postgres (Supabase). Use the Session pooler string.
    let database_url = std::env::var("DATABASE_URL").context("DATABASE_URL is not set")?;
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .acquire_timeout(Duration::from_secs(15))
        .connect(&database_url)
        .await
        .context("couldn't connect to Postgres (check DATABASE_URL)")?;

    let supabase_url = std::env::var("SUPABASE_URL").context("SUPABASE_URL is not set")?;
    let hs_secret = std::env::var("SUPABASE_JWT_SECRET")
        .ok()
        .filter(|s| !s.is_empty());

    let st = AppState {
        ytdlp: Arc::new(ytdlp),
        cache_dir: Arc::new(cache_dir),
        stream_dir: Arc::new(stream_dir),
        stream_cap: cap_mb * 1024 * 1024,
        pool: pool.clone(),
        active: Arc::new(std::sync::Mutex::new(HashSet::new())),
        resolved: Arc::new(Mutex::new(HashMap::new())),
        inflight: Arc::new(Mutex::new(HashMap::new())),
        // At most 2 yt-dlp processes at once, to avoid tripping YouTube's rate limits.
        gate: Arc::new(Semaphore::new(2)),
    };

    match run_ytdlp(&st, 15, &["--version"]).await {
        Ok(v) => tracing::info!("yt-dlp {}", String::from_utf8_lossy(&v).trim()),
        Err(e) => tracing::error!("yt-dlp not usable: {e:#}"),
    }

    let accounts = AccountsState::new(
        pool,
        &supabase_url,
        hs_secret.as_deref(),
        Arc::new(st.clone()),
    );

    let app = Router::new()
        .route("/health", get(health))
        .route("/api/search", get(search))
        .route("/api/resolve/:id", get(resolve_route))
        .route("/api/stream/:id", get(stream))
        .route("/api/prefetch/:id", post(prefetch))
        .route("/api/playlist/:id", get(playlist))
        .with_state(st)
        .merge(accounts::routes(accounts))
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http());

    tracing::info!("lb-server listening on http://{addr}");
    axum::serve(tokio::net::TcpListener::bind(addr).await?, app).await?;
    Ok(())
}
