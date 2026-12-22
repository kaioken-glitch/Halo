//! Generated playlists. Built once a day from search recipes, shared by every user,
//! and kept in `featured.json` so a restart doesn't rebuild them.

use std::{
    collections::{hash_map::DefaultHasher, HashMap},
    hash::{Hash, Hasher},
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::{extract::State, Json};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{search_tracks, AppState, Track};

const SIZE: usize = 25;
const PER_QUERY: usize = 15;

/// (id, title, search queries). Edit freely.
const RECIPES: &[(&str, &str, &[&str])] = &[
    ("rnb-night", "Late Night R&B", &["late night r&b songs", "brent faiyaz official audio", "sza official audio", "daniel caesar official audio"]),
    ("gym-rap", "Gym Hip-Hop", &["workout rap songs", "travis scott official audio", "kendrick lamar official audio", "don toliver official audio"]),
    ("afrobeats", "Afrobeats Now", &["new afrobeats official audio", "burna boy official audio", "rema official audio", "asake official audio"]),
    ("kenya", "Nairobi Mix", &["new kenyan music official", "gengetone official", "sauti sol official audio", "bien official audio"]),
    ("pop", "Pop Right Now", &["new pop songs official audio", "sabrina carpenter official audio", "the weeknd official audio", "dua lipa official audio"]),
    ("chill", "Chill Drive", &["chill vibes songs official audio", "tame impala official audio", "frank ocean official audio", "steve lacy official audio"]),
    ("electronic", "Electronic Focus", &["fred again official audio", "bonobo official audio", "disclosure official audio", "kaytranada official audio"]),
    ("throwback", "2000s Throwbacks", &["2000s r&b hits official video", "usher official video 2004", "rihanna official video 2007", "kanye west official video 2007"]),
];

#[derive(Clone, Serialize, Deserialize)]
pub struct Featured {
    id: String,
    name: String,
    tracks: Vec<Track>,
}

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    day: u64,
    playlists: Vec<Featured>,
}

pub(crate) async fn list(State(st): State<AppState>) -> Json<Value> {
    Json(json!({ "playlists": *st.featured.read().await }))
}

fn today() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() / 86_400)
        .unwrap_or(0)
}

/// Background job: serve what's on disk, rebuild when the day changes.
pub(crate) async fn run(st: AppState, file: PathBuf) {
    let stored: Stored = std::fs::read(&file)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let mut built = stored.day;
    *st.featured.write().await = stored.playlists;

    loop {
        let day = today();
        if day != built && rebuild(&st, day).await {
            built = day;
            let stored = Stored {
                day,
                playlists: st.featured.read().await.clone(),
            };
            if let Ok(bytes) = serde_json::to_vec(&stored) {
                if let Err(e) = tokio::fs::write(&file, bytes).await {
                    tracing::warn!("couldn't save featured playlists: {e}");
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(60 * 60)).await;
    }
}

/// True if at least one playlist was built. A failed one keeps yesterday's version.
async fn rebuild(st: &AppState, day: u64) -> bool {
    let mut any = false;
    for (id, name, queries) in RECIPES {
        // One search at a time, so people using the app still get a yt-dlp slot.
        let mut lists = Vec::new();
        for q in *queries {
            match search_tracks(st, q, PER_QUERY).await {
                Ok(tracks) => lists.push(tracks),
                Err(e) => tracing::warn!("featured search '{q}' failed: {e:#}"),
            }
        }
        let tracks = build(lists, day, SIZE);
        if tracks.is_empty() {
            continue;
        }
        any = true;
        let new = Featured {
            id: id.to_string(),
            name: name.to_string(),
            tracks,
        };
        let mut all = st.featured.write().await;
        match all.iter_mut().find(|p| p.id == new.id) {
            Some(old) => *old = new,
            None => all.push(new),
        }
    }
    any
}

/// Score by search rank (and how many queries found it), at most 2 per artist,
/// and no artist back to back where that can be avoided.
fn build(lists: Vec<Vec<Track>>, seed: u64, size: usize) -> Vec<Track> {
    let mut pool: HashMap<String, (f64, Track)> = HashMap::new();
    for list in lists {
        for (rank, t) in list.into_iter().enumerate() {
            if !(90..=420).contains(&t.duration_secs) {
                continue;
            }
            let entry = pool.entry(title_key(&t.name)).or_insert((0.0, t));
            entry.0 += 1.0 / (rank as f64 + 3.0);
        }
    }

    let mut ranked: Vec<(f64, Track)> = pool
        .into_values()
        .map(|(score, t)| {
            let mut h = DefaultHasher::new();
            (seed, &t.youtube_id).hash(&mut h);
            (score + 0.15 * (h.finish() % 1000) as f64 / 1000.0, t)
        })
        .collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));

    let mut per_artist: HashMap<String, usize> = HashMap::new();
    let mut picked: Vec<Track> = ranked
        .into_iter()
        .map(|(_, t)| t)
        .filter(|t| {
            let n = per_artist.entry(t.artist.to_lowercase()).or_default();
            *n += 1;
            *n <= 2
        })
        .take(size)
        .collect();

    let mut out: Vec<Track> = Vec::with_capacity(picked.len());
    while !picked.is_empty() {
        let i = picked
            .iter()
            .position(|t| out.last().map_or(true, |l| l.artist != t.artist))
            .unwrap_or(0);
        out.push(picked.remove(i));
    }
    out
}

/// "Song (Official Video)" and "Song [HD]" count as the same track.
fn title_key(name: &str) -> String {
    let base = name.split(['(', '[']).next().unwrap_or(name);
    base.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}
