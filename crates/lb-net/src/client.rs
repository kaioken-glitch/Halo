use std::collections::HashSet;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use lb_core::Song;
use serde::de::DeserializeOwned;
use serde::Deserialize;

/// Cheap-to-clone error so it can travel inside UI messages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetError(pub String);

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for NetError {}

impl From<reqwest::Error> for NetError {
    fn from(e: reqwest::Error) -> Self {
        if e.is_connect() {
            NetError("can't reach lb-server (is it running?)".into())
        } else if e.is_timeout() {
            NetError("request timed out".into())
        } else {
            NetError(e.to_string())
        }
    }
}

// ---- wire types (camelCase JSON from lb-server) ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrackDto {
    id: String,
    youtube_id: String,
    name: String,
    artist: String,
    duration_secs: u64,
    cover: String,
}

impl From<TrackDto> for Song {
    fn from(t: TrackDto) -> Self {
        Song {
            id: t.id,
            youtube_id: t.youtube_id,
            name: t.name,
            artist: t.artist,
            duration_secs: u32::try_from(t.duration_secs).unwrap_or(u32::MAX),
            cover: t.cover,
        }
    }
}

#[derive(Deserialize)]
struct SearchResp {
    results: Vec<TrackDto>,
}
#[derive(Deserialize)]
struct ResolveResp {
    track: TrackDto,
}
#[derive(Deserialize)]
struct PlaylistResp {
    name: String,
    tracks: Vec<TrackDto>,
}
#[derive(Deserialize)]
struct StatusResp {
    status: String,
}
#[derive(Deserialize)]
struct ErrorBody {
    error: String,
}
#[derive(Deserialize)]
struct LibraryResp {
    songs: Vec<LibDto>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LibDto {
    id: String,
    youtube_id: String,
    name: String,
    artist: String,
    duration_secs: i64,
    cover: String,
    bytes: i64,
    status: String,
    saved_at: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadStatus {
    Downloading,
    Ready,
    Error,
}

impl DownloadStatus {
    fn parse(s: &str) -> Self {
        match s {
            "ready" => Self::Ready,
            "downloading" => Self::Downloading,
            _ => Self::Error,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibrarySong {
    pub song: Song,
    pub bytes: u64,
    pub status: DownloadStatus,
    pub saved_at: i64,
}

// ---- lyrics (LRCLIB) ----

const LRCLIB: &str = "https://lrclib.net/api";

#[derive(Clone, Debug, PartialEq)]
pub struct LyricLine {
    /// Seconds from track start; `None` for unsynced lyrics.
    pub time: Option<f64>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lyrics {
    pub lines: Vec<LyricLine>,
    pub synced: bool,
    pub instrumental: bool,
}

impl Lyrics {
    /// Index of the line being sung at `pos` seconds (synced lyrics only).
    pub fn current_index(&self, pos: f64) -> Option<usize> {
        if !self.synced {
            return None;
        }
        self.lines
            .iter()
            .rposition(|l| l.time.is_some_and(|t| t <= pos))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcDto {
    #[serde(default)]
    instrumental: bool,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
}

impl LrcDto {
    fn into_lyrics(self) -> Option<Lyrics> {
        if self.instrumental {
            return Some(Lyrics {
                lines: vec![],
                synced: false,
                instrumental: true,
            });
        }
        if let Some(lines) = self
            .synced_lyrics
            .as_deref()
            .map(parse_lrc)
            .filter(|l| !l.is_empty())
        {
            return Some(Lyrics {
                lines,
                synced: true,
                instrumental: false,
            });
        }
        let lines: Vec<LyricLine> = self
            .plain_lyrics?
            .lines()
            .map(|l| LyricLine {
                time: None,
                text: l.trim().to_string(),
            })
            .collect();
        if lines.iter().all(|l| l.text.is_empty()) {
            None
        } else {
            Some(Lyrics {
                lines,
                synced: false,
                instrumental: false,
            })
        }
    }
}

fn parse_stamp(s: &str) -> Option<f64> {
    let (m, sec) = s.split_once(':')?;
    Some(m.parse::<u32>().ok()? as f64 * 60.0 + sec.parse::<f64>().ok()?)
}

/// `[01:23.45] text` lines (several stamps per line allowed); metadata tags are skipped.
fn parse_lrc(src: &str) -> Vec<LyricLine> {
    let mut out = Vec::new();
    for raw in src.lines() {
        let mut rest = raw.trim();
        let mut times = Vec::new();
        let mut skip = false;
        while let Some(s) = rest.strip_prefix('[') {
            let Some(end) = s.find(']') else {
                skip = true;
                break;
            };
            match parse_stamp(&s[..end]) {
                Some(t) => times.push(t),
                None => {
                    skip = true;
                    break;
                }
            }
            rest = s[end + 1..].trim_start();
        }
        if skip || times.is_empty() {
            continue;
        }
        for t in times {
            out.push(LyricLine {
                time: Some(t),
                text: rest.to_string(),
            });
        }
    }
    out.sort_by(|a, b| {
        a.time
            .partial_cmp(&b.time)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

/// YouTube titles: drop "(Official Video)" / "[HD]" and a leading "Artist - ".
fn clean_title(s: &str) -> String {
    let mut out = String::new();
    let mut depth = 0i32;
    for ch in s.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    let out = out.trim();
    out.split_once(" - ")
        .map_or(out, |(_, t)| t)
        .trim()
        .to_string()
}

/// Channel names: "Drake - Topic", "DrakeVEVO".
fn clean_artist(s: &str) -> String {
    let a = s.trim().trim_end_matches(" - Topic");
    a.strip_suffix("VEVO").unwrap_or(a).trim().to_string()
}

// ---- client ----

pub(crate) struct Inner {
    pub base: String,
    pub http: reqwest::Client,
    pub cover_dir: PathBuf,
}

#[derive(Clone)]
pub struct Client {
    pub(crate) inner: Arc<Inner>,
}

impl Client {
    pub fn new(base: impl Into<String>, cover_dir: PathBuf) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(60))
            .user_agent("HALO/0.0.1")
            .build()
            .expect("reqwest client");
        Self {
            inner: Arc::new(Inner {
                base: base.into().trim_end_matches('/').to_string(),
                http,
                cover_dir,
            }),
        }
    }

    pub fn base(&self) -> &str {
        &self.inner.base
    }

    /// URL the audio engine streams from (Range supported by the server).
    pub fn stream_url(&self, youtube_id: &str) -> String {
        format!("{}/api/stream/{youtube_id}", self.inner.base)
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.inner.base)
    }

    async fn request<T: DeserializeOwned>(&self, rb: reqwest::RequestBuilder) -> Result<T, NetError> {
        let resp = rb.send().await?;
        let status = resp.status();
        let bytes = resp.bytes().await?;
        if !status.is_success() {
            let msg = serde_json::from_slice::<ErrorBody>(&bytes)
                .map(|b| b.error)
                .unwrap_or_else(|_| format!("HTTP {status}"));
            return Err(NetError(msg));
        }
        serde_json::from_slice(&bytes).map_err(|e| NetError(format!("bad response: {e}")))
    }

    pub async fn health(&self) -> Result<(), NetError> {
        let resp = self.inner.http.get(self.url("/health")).send().await?;
        if resp.status().is_success() {
            Ok(())
        } else {
            Err(NetError(format!("HTTP {}", resp.status())))
        }
    }

    /// Quality-filtered YouTube search.
    pub async fn search(&self, query: &str, limit: usize) -> Result<Vec<Song>, NetError> {
        let rb = self
            .inner
            .http
            .get(self.url("/api/search"))
            .query(&[("q", query), ("limit", &limit.to_string())]);
        let r: SearchResp = self.request(rb).await?;
        Ok(r.results.into_iter().map(Song::from).collect())
    }

    /// Runs several searches concurrently and interleaves the results (so a shelf
    /// isn't five songs by the same artist in a row), de-duplicated by song id.
    /// Fails only if every query failed.
    pub async fn search_many(&self, queries: Vec<String>, per_query: usize) -> Result<Vec<Song>, NetError> {
        let handles: Vec<_> = queries
            .into_iter()
            .map(|q| {
                let c = self.clone();
                tokio::spawn(async move { c.search(&q, per_query).await })
            })
            .collect();

        let mut lists = Vec::new();
        let mut last_err = None;
        for h in handles {
            match h.await {
                Ok(Ok(songs)) => lists.push(songs),
                Ok(Err(e)) => last_err = Some(e),
                Err(e) => last_err = Some(NetError(e.to_string())),
            }
        }
        if lists.is_empty() {
            if let Some(e) = last_err {
                return Err(e);
            }
        }
        Ok(interleave(lists))
    }

    pub async fn resolve(&self, youtube_id: &str) -> Result<Song, NetError> {
        let rb = self.inner.http.get(self.url(&format!("/api/resolve/{youtube_id}")));
        let r: ResolveResp = self.request(rb).await?;
        Ok(r.track.into())
    }

    /// Import a YouTube playlist (name, tracks); no quality filtering.
    pub async fn playlist(&self, playlist_id: &str) -> Result<(String, Vec<Song>), NetError> {
        let rb = self.inner.http.get(self.url(&format!("/api/playlist/{playlist_id}")));
        let r: PlaylistResp = self.request(rb).await?;
        Ok((r.name, r.tracks.into_iter().map(Song::from).collect()))
    }

    /// Starts a background download on the server. Poll `library()` for progress.
    pub async fn download(&self, youtube_id: &str) -> Result<DownloadStatus, NetError> {
        let rb = self.inner.http.post(self.url(&format!("/api/download/{youtube_id}")));
        let r: StatusResp = self.request(rb).await?;
        Ok(DownloadStatus::parse(&r.status))
    }

    pub async fn library(&self) -> Result<Vec<LibrarySong>, NetError> {
        let rb = self.inner.http.get(self.url("/api/library"));
        let r: LibraryResp = self.request(rb).await?;
        Ok(r
            .songs
            .into_iter()
            .map(|d| LibrarySong {
                bytes: d.bytes.max(0) as u64,
                status: DownloadStatus::parse(&d.status),
                saved_at: d.saved_at,
                song: Song {
                    id: d.id,
                    youtube_id: d.youtube_id,
                    name: d.name,
                    artist: d.artist,
                    duration_secs: d.duration_secs.max(0) as u32,
                    cover: d.cover,
                },
            })
            .collect())
    }

    pub async fn delete(&self, youtube_id: &str) -> Result<(), NetError> {
        let rb = self.inner.http.delete(self.url(&format!("/api/library/{youtube_id}")));
        let _: serde_json::Value = self.request(rb).await?;
        Ok(())
    }

    /// Lyrics from LRCLIB. `Ok(None)` means none found. Prefers synced over plain.
    pub async fn lyrics(
        &self,
        artist: &str,
        title: &str,
        duration_secs: u32,
    ) -> Result<Option<Lyrics>, NetError> {
        let artist = clean_artist(artist);
        let title = clean_title(title);
        let dur = duration_secs.to_string();

        // Exact match (artist + title + duration) first.
        let resp = self
            .inner
            .http
            .get(format!("{LRCLIB}/get"))
            .query(&[
                ("artist_name", artist.as_str()),
                ("track_name", title.as_str()),
                ("duration", dur.as_str()),
            ])
            .send()
            .await?;
        if resp.status().is_success() {
            let bytes = resp.bytes().await?;
            let dto: LrcDto = serde_json::from_slice(&bytes)
                .map_err(|e| NetError(format!("bad response: {e}")))?;
            if let Some(l) = dto.into_lyrics() {
                return Ok(Some(l));
            }
        } else if resp.status() != reqwest::StatusCode::NOT_FOUND {
            return Err(NetError(format!("HTTP {}", resp.status())));
        }

        // Fallback: fuzzy search, first usable hit.
        let resp = self
            .inner
            .http
            .get(format!("{LRCLIB}/search"))
            .query(&[("track_name", title.as_str()), ("artist_name", artist.as_str())])
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(NetError(format!("HTTP {}", resp.status())));
        }
        let bytes = resp.bytes().await?;
        let list: Vec<LrcDto> = serde_json::from_slice(&bytes)
            .map_err(|e| NetError(format!("bad response: {e}")))?;
        Ok(list.into_iter().find_map(LrcDto::into_lyrics))
    }
}

/// Round-robin merge, first occurrence of each id wins.
fn interleave(lists: Vec<Vec<Song>>) -> Vec<Song> {
    let longest = lists.iter().map(Vec::len).max().unwrap_or(0);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for i in 0..longest {
        for l in &lists {
            if let Some(s) = l.get(i) {
                if seen.insert(s.id.clone()) {
                    out.push(s.clone());
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(id: &str) -> Song {
        Song {
            id: id.into(),
            youtube_id: id.into(),
            name: id.into(),
            artist: String::new(),
            duration_secs: 0,
            cover: String::new(),
        }
    }

    #[test]
    fn interleave_round_robins_and_dedupes() {
        let out = interleave(vec![vec![s("a"), s("b"), s("c")], vec![s("x"), s("a")]]);
        let ids: Vec<_> = out.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["a", "x", "b", "c"]);
    }

    #[test]
    fn track_dto_parses_server_json() {
        let j = r#"{"results":[{"id":"yt_abcdefghijk","youtubeId":"abcdefghijk","name":"N","artist":"A",
            "durationSecs":248,"cover":"https://i.ytimg.com/vi/abcdefghijk/hqdefault.jpg","streamUrl":"/api/stream/abcdefghijk"}]}"#;
        let r: SearchResp = serde_json::from_str(j).unwrap();
        let song: Song = r.results.into_iter().next().unwrap().into();
        assert_eq!(song.duration_label(), "4:08");
    }

    #[test]
    fn lrc_parses_stamps_and_skips_tags() {
        let l = parse_lrc("[ar:Someone]\n[00:12.50] hello\n[00:01.00][00:30.00] again\n");
        let got: Vec<_> = l.iter().map(|x| (x.time.unwrap(), x.text.as_str())).collect();
        assert_eq!(got, [(1.0, "again"), (12.5, "hello"), (30.0, "again")]);
    }

    #[test]
    fn titles_are_cleaned() {
        assert_eq!(clean_title("Drake - One Dance (Official Video) [HD]"), "One Dance");
        assert_eq!(clean_artist("DrakeVEVO"), "Drake");
    }
}