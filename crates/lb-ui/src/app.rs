//! HALO shell: borderless window, floating glass sidebar, thin toolbar, page host with
//! spring transitions, floating player bar, and the live Home page (search + shelves + covers).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use iced::event::{self, Event};
use iced::font::{Family, Weight};
use iced::keyboard::{self, key::Named};
use iced::widget::text::Wrapping;
use iced::widget::{
    button, column, container, image, mouse_area, row, scrollable, shader, slider, stack, text,
    text_input, Column, Row,
};
use iced::{
    window, Alignment, Background, Border, Color, Element, Font, Length, Padding, Size,
    Subscription, Task, Theme,
};
use lb_audio::{output_devices, Player, Queue, Repeat, EQ_BANDS};
use lb_core::nav::History;
use lb_core::route::Route;
use lb_core::shelf::{self, ShelfPlan};
use lb_core::{Song, APP_NAME};
use lb_design::fonts;
use lb_design::tokens::text as ty;
use lb_design::tokens::{Material, Rgba, Theme as Mode, Tokens};
use lb_design::{Animator, Rgb, Spring};
use lb_gfx::{Glass, Layer, Squircle};
use lb_net::{
    Client, CoverImage, DownloadStatus, LibrarySong, Lyrics, NetError, Profile, RemotePlaylist,
};

use crate::icons::{self, Icon};
use crate::lava;

// ---------- layout ----------

const SIDEBAR_W: f32 = 220.0;
const SIDEBAR_LEFT: f32 = 20.0;
const SIDEBAR_GAP: f32 = 8.0;
const SIDEBAR_TOP: f32 = 16.0;
/// Space under the sidebar card, so the player bar has room (LB uses calc(100% - 130px)).
const SIDEBAR_BOTTOM: f32 = 96.0;
const SLOT_W: f32 = SIDEBAR_LEFT + SIDEBAR_W + SIDEBAR_GAP;

const TOOLBAR_H: f32 = 52.0;
const PLAYER_H: f32 = 76.0;
const PLAYER_MAX_W: f32 = 860.0;
const PLAYER_BOTTOM: f32 = 16.0;
const SLIDE_PX: f32 = 24.0;
/// Sidebar logo size (the artwork is ~1.6:1).
const LOGO_W: f32 = 68.0;
const LOGO_H: f32 = 42.0;
/// Distance from the window bottom to the top of the Now Playing volume row (popover sits above it).
const NP_VOLUME_BOTTOM: f32 = 196.0;

/// Card tile and gutter.
const TILE: f32 = 168.0;
const GUT: f32 = 20.0;
const SHELF_MAX_SONGS: usize = 14;
const SHELF_PER_QUERY: usize = 6;
const SEARCH_DEBOUNCE_MS: u64 = 300;

const GENRES: [&str; 9] = [
    "All",
    "Hip-Hop",
    "Pop",
    "Rock",
    "Jazz",
    "Electronic",
    "Classical",
    "R&B",
    "Blues",
];

#[derive(Debug, Clone)]
enum Msg {
    Go(Route),
    Back,
    Forward,
    ToggleTheme,
    ClearArtwork,
    DownloadMissing,
    MissingQueued(Result<(), NetError>),
    ToggleNormalize,
    EqBand(usize, f32),
    EqPreset([f32; 5]),
    SetDevice(Option<String>),
    RefreshDevices,
    Frame(Instant),
    LavaTick(Instant),
    Resized(Size),
    Genre(usize),
    TogglePlay,
    ToggleShuffle,
    ToggleRepeat,
    Drag,
    Minimize,
    ToggleMaximize,
    Close,
    // network
    Health(Result<(), NetError>),
    Retry,
    SearchInput(String),
    ClearSearch,
    SearchDebounced(u64),
    SearchDone(u64, Result<Vec<Song>, NetError>),
    ShelfLoaded(u64, &'static str, Result<Vec<Song>, NetError>),
    CoverLoaded(String, Result<Arc<CoverImage>, NetError>),
    // playback
    Play(Song),
    Tick,
    Hover(String),
    Next,
    Prev,
    SeekChange(f32),
    SeekRelease,
    Volume(f32),
    ToggleQueue,
    JumpTo(usize),
    ToggleExpand,
    Collapse,
    LyricsLoaded(String, Result<Option<Lyrics>, NetError>),
    CycleVolume,
    VolumeEnter,
    VolumeLeave,
    VolumeHide(u64),
    VolumeRelease,
    // library
    LibraryLoaded(Result<Vec<LibrarySong>, NetError>),
    LibraryPoll,
    Download(Song),
    Downloaded(Result<DownloadStatus, NetError>),
    DeleteSong(String),
    Deleted(Result<(), NetError>),
    PlayLibrary,
    // auth
    Noop,
    AuthEmail(String),
    AuthPassword(String),
    AuthToggleMode,
    AuthSubmit,
    AuthGoogle,
    AuthDone(Result<Option<lb_net::Session>, NetError>),
    SignOut,
    ToggleAccounts,
    AddAccount,
    CancelAddAccount,
    SwitchAccount(String),
    Switched(bool),
    ReloadAccount,
    Me(Result<Profile, NetError>),
    // playlists
    PlaylistsLoaded(Result<Vec<RemotePlaylist>, NetError>),
    NewPlaylistName(String),
    CreatePlaylist,
    ToggleNewPlaylist,
    SetDark(bool),
    ToggleReduceMotion,
    TogglePreload,
    SetRepeat(u8),
    SetStart(Route),
    ConfirmClearDownloads(bool),
    ClearDownloads,
    DownloadsCleared(bool),
    DeletePlaylist(String),
    OpenPlaylist(String),
    PlayPlaylist(String, usize),
    RemoveFromPlaylist(String, String),
    PlaylistOp(Result<(), NetError>),
    OpenPicker(Song),
    ClosePicker,
    AddToPlaylist(String),
    // featured
    FeaturedLoaded(Result<Vec<RemotePlaylist>, NetError>),
    OpenFeatured(String),
    PlayFeatured(String, usize),
    SaveFeatured(String),
    FeaturedSaved(Result<(), NetError>),
    DownloadFeatured(String),
    FeaturedQueued(Result<(), NetError>),
    // recently played
    RecentLoaded(Result<Vec<Song>, NetError>),
    ClearRecent,
    Played(Result<(), NetError>),
}

// ---------- state ----------

enum Cover {
    Loading,
    Ready(image::Handle),
    Failed,
}

enum ShelfState {
    Loading,
    Ready(Vec<Song>),
    Failed(String),
}

struct Shelf {
    plan: ShelfPlan,
    state: ShelfState,
}

enum SearchState {
    Idle,
    Loading,
    Ready(Vec<Song>),
    Failed(String),
}

enum LyricsState {
    Loading,
    Ready(Lyrics),
    Missing,
    Failed(String),
}

enum LibState {
    Loading,
    Ready(Vec<LibrarySong>),
    Failed(String),
}

enum PlaylistsState {
    Loading,
    Ready(Vec<RemotePlaylist>),
    Failed(String),
}

enum RecentState {
    Loading,
    Ready(Vec<Song>),
    Failed(String),
}

struct Halo {
    mode: Mode,
    history: History,
    slide: Animator,
    dir: f32,
    last: Option<Instant>,
    win: Size,
    genre: usize,
    // playback
    current: Option<Song>,
    playing: bool,
    shuffle: bool,
    repeat: Repeat,
    volume: f32,
    seek_drag: Option<f32>,
    show_queue: bool,
    expanded: bool,
    show_volume: bool,
    volume_hover: bool,
    volume_drag: bool,
    volume_gen: u64,
    queue: Queue<Song>,
    player: Option<Player>,
    tick_running: bool,
    // network
    net: Client,
    server_ok: Option<bool>,
    epoch: u64,
    shelves: Vec<Shelf>,
    shelf_cache: HashMap<String, Vec<Song>>,
    query: String,
    search_gen: u64,
    search: SearchState,
    covers: HashMap<String, Cover>,
    palettes: HashMap<String, lava::Palette>,
    lava: lava::LavaState,
    lyrics: HashMap<String, LyricsState>,
    library: LibState,
    lib_polling: bool,
    pending_prefetch: Option<(String, std::time::Instant)>,
    last_prefetched_id: Option<String>,
    // account
    signed_in: bool,
    accounts: Vec<lb_net::SavedAccount>,
    show_accounts: bool,
    artwork_note: Option<&'static str>,
    normalize: bool,
    eq: [f32; 5],
    /// `None` follows the system default.
    device: Option<String>,
    devices: Vec<String>,
    device_failed: bool,
    profile: Option<Profile>,
    auth_signup: bool,
    auth_email: String,
    auth_password: String,
    auth_busy: bool,
    auth_error: Option<String>,
    auth_notice: Option<String>,
    playlists: PlaylistsState,
    open_playlist: Option<String>,
    new_playlist: String,
    naming_playlist: bool,
    preload: bool,
    start_route: Route,
    confirm_clear: bool,
    clearing: bool,
    clear_failed: bool,
    featured: Vec<RemotePlaylist>,
    open_featured: Option<String>,
    featured_note: Option<String>,
    picker: Option<Song>,
    recent: RecentState,
    logo_white: image::Handle,
    logo_black: image::Handle,
    /// TODO(lb-platform): read the OS "reduce motion" setting.
    reduce_motion: bool,
}

// ---------- small helpers ----------

fn col(c: Rgb) -> Color {
    Color::from_rgb8(c.r, c.g, c.b)
}

fn rgba(c: Rgba) -> Color {
    Color::from_rgba8(c.rgb.r, c.rgb.g, c.rgb.b, c.a)
}

fn with_alpha(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

fn arr(c: Rgb, a: f32) -> [f32; 4] {
    [
        c.r as f32 / 255.0,
        c.g as f32 / 255.0,
        c.b as f32 / 255.0,
        a,
    ]
}

fn pad(top: f32, right: f32, bottom: f32, left: f32) -> Padding {
    Padding {
        top,
        right,
        bottom,
        left,
    }
}

fn fmt_time(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// DM Sans (body, controls).
/// The embedded Medium face renders as garbled glyphs, so Medium (450..=549) is mapped to
/// Semibold until `fonts::DM_MEDIUM` is fixed.
fn body(weight: u16) -> Font {
    let weight = match weight {
        0..=449 => Weight::Normal,
        _ => Weight::Semibold,
    };
    Font {
        family: Family::Name(fonts::FAMILY),
        weight,
        ..Font::DEFAULT
    }
}

/// Syne (page titles, wordmark, card names).
fn display(weight: u16) -> Font {
    let weight = if weight >= 750 {
        Weight::ExtraBold
    } else {
        Weight::Bold
    };
    Font {
        family: Family::Name(fonts::DISPLAY_FAMILY),
        weight,
        ..Font::DEFAULT
    }
}

fn fill_bg(c: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(c)),
        ..container::Style::default()
    }
}

fn card_style(bg: Color, border: Color, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: border,
            width: 1.0,
            radius: radius.into(),
        },
        ..container::Style::default()
    }
}

fn fill_dot(c: Color, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(c)),
        border: Border {
            radius: radius.into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

fn gap<'a>(w: Length, h: Length) -> Element<'a, Msg> {
    container(row![]).width(w).height(h).into()
}

fn ghost(t: Tokens) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let (bg, fg) = match status {
            button::Status::Hovered => (Some(rgba(t.fill)), t.label),
            button::Status::Pressed => (
                Some(rgba(Rgba {
                    a: (t.fill.a * 1.8).min(1.0),
                    ..t.fill
                })),
                t.label,
            ),
            button::Status::Disabled => (None, t.tertiary_label),
            button::Status::Active => (None, t.label),
        };
        button::Style {
            background: bg.map(Background::Color),
            text_color: col(fg),
            border: Border {
                radius: 10.0.into(),
                ..Border::default()
            },
            ..button::Style::default()
        }
    }
}

fn route_icon(r: Route) -> Icon {
    match r {
        Route::Home => Icon::House,
        Route::Search => Icon::Search,
        Route::Library => Icon::Vinyl,
        Route::Playlists => Icon::Playlist,
        Route::Recent => Icon::History,
        Route::Settings => Icon::Gear,
    }
}

fn today() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() / 86_400)
        .unwrap_or(0)
}

fn grid_cols(main_w: f32) -> usize {
    ((((main_w - 56.0 + GUT) / (TILE + GUT)).floor()) as usize).clamp(1, 8)
}

// ---------- app ----------

impl Halo {
    fn new() -> (Self, Task<Msg>) {
        let base = lb_net::resolve_server_url();
        let player = match Player::new(&base) {
            Ok(p) => {
                p.set_volume(0.7);
                Some(p)
            }
            Err(e) => {
                eprintln!("audio disabled: {e}");
                None
            }
        };
        let mut app = Self {
            mode: Mode::Dark,
            history: History::new(Route::Home),
            slide: Animator::new(1.0, Spring::page()),
            dir: 1.0,
            last: None,
            win: Size::new(1280.0, 800.0),
            genre: 0,
            current: None,
            playing: false,
            shuffle: false,
            repeat: Repeat::Off,
            volume: 70.0,
            seek_drag: None,
            show_queue: false,
            expanded: false,
            show_volume: false,
            volume_hover: false,
            volume_drag: false,
            volume_gen: 0,
            queue: Queue::new(),
            player,
            tick_running: false,
            net: Client::new(base, lb_net::default_cover_dir()),
            server_ok: None,
            epoch: 0,
            shelves: Vec::new(),
            shelf_cache: HashMap::new(),
            query: String::new(),
            search_gen: 0,
            search: SearchState::Idle,
            covers: HashMap::new(),
            palettes: HashMap::new(),
            lava: lava::LavaState::default(),
            lyrics: HashMap::new(),
            library: LibState::Loading,
            lib_polling: false,
            pending_prefetch: None,
            last_prefetched_id: None,
            signed_in: false,
            accounts: Vec::new(),
            show_accounts: false,
            artwork_note: None,
            normalize: false,
            eq: [0.0; 5],
            device: None,
            devices: output_devices(),
            device_failed: false,
            profile: None,
            auth_signup: false,
            auth_email: String::new(),
            auth_password: String::new(),
            auth_busy: false,
            auth_error: None,
            auth_notice: None,
            playlists: PlaylistsState::Loading,
            open_playlist: None,
            new_playlist: String::new(),
            naming_playlist: false,
            preload: true,
            start_route: Route::Home,
            confirm_clear: false,
            clearing: false,
            clear_failed: false,
            featured: Vec::new(),
            open_featured: None,
            featured_note: None,
            picker: None,
            recent: RecentState::Loading,
            logo_white: image::Handle::from_bytes(
                &include_bytes!("../../../assets/logo-white.png")[..],
            ),
            logo_black: image::Handle::from_bytes(
                &include_bytes!("../../../assets/logo-black.png")[..],
            ),
            reduce_motion: false,
        };
        // A refresh token in the keychain means we were signed in last time.
        app.signed_in = app.net.session().is_some();
        app.accounts = app.net.accounts();
        app.apply_prefs();
        let mut boot = vec![app.ping(), app.load_shelves(), app.load_featured()];
        if app.signed_in {
            boot.push(app.account_tasks());
        }
        boot.push(app.on_enter());
        let boot = Task::batch(boot);
        (app, boot)
    }

    /// Polls the player every 250 ms while something is playing (progress + end of track).
    fn start_tick(&mut self) -> Task<Msg> {
        if self.tick_running {
            return Task::none();
        }
        self.tick_running = true;
        Task::perform(lb_net::sleep_ms(250), |_| Msg::Tick)
    }

    /// Songs on screen that contain `song`: search results or the shelf it was clicked in.
    fn context_songs(&self, song: &Song) -> Vec<Song> {
        if self.history.current() == Route::Library {
            let list = self.ready_library_songs();
            if list.iter().any(|s| s.id == song.id) {
                return list;
            }
        }
        if self.history.current() == Route::Recent {
            if let RecentState::Ready(list) = &self.recent {
                if list.iter().any(|s| s.id == song.id) {
                    return list.clone();
                }
            }
        }
        if !self.query.trim().is_empty() {
            if let SearchState::Ready(songs) = &self.search {
                if songs.iter().any(|s| s.id == song.id) {
                    return songs.clone();
                }
            }
        }
        for shelf in &self.shelves {
            if let ShelfState::Ready(songs) = &shelf.state {
                if songs.iter().any(|s| s.id == song.id) {
                    return songs.clone();
                }
            }
        }
        vec![song.clone()]
    }

    /// Start playing `song` right now.
    fn start(&mut self, song: Song) -> Task<Msg> {
        if let Some(p) = &self.player {
            p.play(&song.youtube_id);
        }
        let record = if self.signed_in {
            let c = self.net.clone();
            let s = song.clone();
            Task::perform(async move { c.record_play(&s).await }, Msg::Played)
        } else {
            Task::none()
        };
        self.current = Some(song);
        self.playing = true;
        self.seek_drag = None;
        Task::batch([self.start_tick(), self.ensure_lyrics(), record])
    }

    /// Fetch lyrics for the current song, only while Now Playing is open.
    fn ensure_lyrics(&mut self) -> Task<Msg> {
        if !self.expanded {
            return Task::none();
        }
        let Some(song) = self.current.clone() else {
            return Task::none();
        };
        if matches!(
            self.lyrics.get(&song.id),
            Some(LyricsState::Loading | LyricsState::Ready(_) | LyricsState::Missing)
        ) {
            return Task::none();
        }
        self.lyrics.insert(song.id.clone(), LyricsState::Loading);
        let c = self.net.clone();
        let id = song.id.clone();
        Task::perform(
            async move { c.lyrics(&song.artist, &song.name, song.duration_secs).await },
            move |r| Msg::LyricsLoaded(id.clone(), r),
        )
    }

    /// First name from the signed-in profile.
    fn display_name(&self) -> Option<String> {
        self.profile
            .as_ref()
            .map(|p| {
                p.display_name
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_string()
            })
            .filter(|s| !s.is_empty())
    }

    /// A 401 means the session is gone: drop it and show the sign-in screen.
    fn session_lost(&mut self, e: &NetError) -> bool {
        if !e.0.starts_with("401") {
            return false;
        }
        self.net.sign_out();
        self.signed_in = false;
        self.accounts = self.net.accounts();
        self.show_accounts = false;
        self.profile = None;
        self.auth_error = Some("Your session expired. Please sign in again.".into());
        if let Some(p) = &self.player {
            p.pause();
        }
        self.playing = false;
        true
    }

    /// Everything that needs a signed-in user.
    /// Stops playback and drops everything belonging to the current account from the screen.
    fn leave_account(&mut self) {
        self.accounts = self.net.accounts();
        self.show_accounts = false;
        self.signed_in = false;
        self.profile = None;
        self.playlists = PlaylistsState::Loading;
        self.recent = RecentState::Loading;
        self.library = LibState::Loading;
        self.open_playlist = None;
        self.open_featured = None;
        self.naming_playlist = false;
        self.new_playlist.clear();
        self.picker = None;
        if let Some(p) = &self.player {
            p.pause();
        }
        self.playing = false;
        self.current = None;
        self.queue = Queue::new();
        self.expanded = false;
        self.show_queue = false;
        self.history = History::new(Route::Home);
        self.auth_password.clear();
        self.auth_error = None;
    }

    fn account_tasks(&mut self) -> Task<Msg> {
        self.profile = None;
        self.playlists = PlaylistsState::Loading;
        self.recent = RecentState::Loading;
        self.library = LibState::Loading;
        let c = self.net.clone();
        let me = Task::perform(async move { c.me().await }, Msg::Me);
        Task::batch([
            me,
            self.load_playlists(),
            self.load_recent(),
            self.load_library(),
        ])
    }

    fn load_playlists(&self) -> Task<Msg> {
        let c = self.net.clone();
        Task::perform(async move { c.playlists().await }, Msg::PlaylistsLoaded)
    }

    fn load_recent(&self) -> Task<Msg> {
        let c = self.net.clone();
        Task::perform(async move { c.recent().await }, Msg::RecentLoaded)
    }

    /// Like `request_covers`, for bare image URLs (avatars).
    fn request_cover_urls(&mut self, urls: Vec<String>) -> Task<Msg> {
        let mut tasks = Vec::new();
        for url in urls {
            if url.is_empty() || self.covers.contains_key(&url) {
                continue;
            }
            self.covers.insert(url.clone(), Cover::Loading);
            let c = self.net.clone();
            tasks.push(Task::perform(
                async move {
                    let r = c.cover(&url).await;
                    (url, r)
                },
                |(url, r)| Msg::CoverLoaded(url, r.map(Arc::new)),
            ));
        }
        Task::batch(tasks)
    }

    fn ping(&self) -> Task<Msg> {
        let c = self.net.clone();
        Task::perform(async move { c.health().await }, Msg::Health)
    }

    /// Plan today's shelves for the active chip and fetch whatever isn't cached.
    fn load_shelves(&mut self) -> Task<Msg> {
        self.epoch += 1;
        let epoch = self.epoch;
        let plans = shelf::plan(GENRES[self.genre], today());

        let mut tasks = Vec::new();
        let mut shelves = Vec::with_capacity(plans.len());
        for plan in plans {
            let key = format!("{}:{}", plan.id, plan.queries.len());
            if let Some(songs) = self.shelf_cache.get(&key) {
                shelves.push(Shelf {
                    state: ShelfState::Ready(songs.clone()),
                    plan,
                });
            } else {
                let c = self.net.clone();
                let queries = plan.queries.clone();
                let id = plan.id;
                tasks.push(Task::perform(
                    async move { c.search_many(queries, SHELF_PER_QUERY).await },
                    move |r| Msg::ShelfLoaded(epoch, id, r),
                ));
                shelves.push(Shelf {
                    state: ShelfState::Loading,
                    plan,
                });
            }
        }
        self.shelves = shelves;

        // Covers for shelves served from the cache.
        let cached: Vec<Song> = self
            .shelves
            .iter()
            .filter_map(|s| match &s.state {
                ShelfState::Ready(songs) => Some(songs.iter().take(SHELF_MAX_SONGS).cloned()),
                _ => None,
            })
            .flatten()
            .collect();
        tasks.push(self.request_covers(&cached));
        Task::batch(tasks)
    }

    /// Kick off cover downloads for songs we haven't seen yet.
    fn request_covers(&mut self, songs: &[Song]) -> Task<Msg> {
        let mut tasks = Vec::new();
        for s in songs {
            if s.cover.is_empty() || self.covers.contains_key(&s.cover) {
                continue;
            }
            self.covers.insert(s.cover.clone(), Cover::Loading);
            let c = self.net.clone();
            let url = s.cover.clone();
            tasks.push(Task::perform(
                async move {
                    let r = c.cover(&url).await;
                    (url, r)
                },
                |(url, r)| Msg::CoverLoaded(url, r.map(Arc::new)),
            ));
        }
        Task::batch(tasks)
    }

    fn navigate(&mut self, moved: bool, dir: f32) {
        if !moved {
            return;
        }
        self.dir = dir;
        self.slide.jump_to(0.0);
        if self.reduce_motion {
            self.slide.jump_to(1.0);
        } else {
            self.slide.set_target(1.0);
            self.last = None;
        }
    }

    fn apply_prefs(&mut self) {
        let Some(text) = prefs_path().and_then(|p| std::fs::read_to_string(p).ok()) else {
            return;
        };
        for (key, v) in text.lines().filter_map(|l| l.split_once('=')) {
            let on = v == "1";
            match key {
                "dark" => self.mode = if on { Mode::Dark } else { Mode::Light },
                "reduce_motion" => self.reduce_motion = on,
                "preload" => self.preload = on,
                "shuffle" => self.shuffle = on,
                "normalize" => self.normalize = on,
                "device" => self.device = (!v.is_empty()).then(|| v.to_string()),
                "eq" => {
                    for (slot, g) in self.eq.iter_mut().zip(v.split(',')) {
                        *slot = g.parse::<f32>().unwrap_or(0.0).clamp(-12.0, 12.0);
                    }
                }
                "repeat" => self.repeat = repeat_from(v.parse().unwrap_or(0)),
                "volume" => self.volume = v.parse::<f32>().unwrap_or(70.0).clamp(0.0, 100.0),
                "start" => {
                    self.start_route = match v {
                        "library" => Route::Library,
                        "playlists" => Route::Playlists,
                        _ => Route::Home,
                    }
                }
                _ => {}
            }
        }
        self.queue.set_shuffle(self.shuffle);
        self.queue.set_repeat(self.repeat);
        if self.device.is_some() {
            self.open_player();
        }
        self.apply_audio();
        self.history = History::new(self.start_route);
    }

    fn apply_audio(&self) {
        if let Some(p) = &self.player {
            p.set_volume(self.volume / 100.0);
            p.set_equalizer(self.eq);
            p.set_normalize(self.normalize);
        }
    }

    /// Moves playback to `self.device`, carrying on from the same spot.
    fn open_player(&mut self) {
        let at = self.player.as_ref().map_or(0.0, |p| p.position_secs());
        match Player::with_device(self.net.base(), self.device.clone()) {
            Ok(p) => {
                self.device_failed = false;
                self.player = Some(p);
                self.apply_audio();
                if let (Some(p), Some(song)) = (&self.player, &self.current) {
                    p.play_url(&format!("/api/stream/{}", song.youtube_id), at);
                    if !self.playing {
                        p.pause();
                    }
                }
            }
            // The old player, if any, keeps going.
            Err(e) => {
                eprintln!("audio: {e}");
                self.device_failed = true;
            }
        }
    }

    fn prefs_text(&self) -> String {
        format!(
            "dark={}\nreduce_motion={}\npreload={}\nshuffle={}\nrepeat={}\nvolume={}\nstart={}\nnormalize={}\neq={}\ndevice={}\n",
            matches!(self.mode, Mode::Dark) as u8,
            self.reduce_motion as u8,
            self.preload as u8,
            self.shuffle as u8,
            match self.repeat {
                Repeat::Off => 0,
                Repeat::All => 1,
                Repeat::One => 2,
            },
            self.volume,
            match self.start_route {
                Route::Library => "library",
                Route::Playlists => "playlists",
                _ => "home",
            },
            self.normalize as u8,
            self.eq.map(|g| g.to_string()).join(","),
            self.device.as_deref().unwrap_or(""),
        )
    }

    /// Runs the message, then writes preferences if any of them changed.
    fn update(&mut self, msg: Msg) -> Task<Msg> {
        let before = self.prefs_text();
        let released = matches!(msg, Msg::VolumeRelease);
        let task = self.handle(msg);
        let after = self.prefs_text();
        if released || (after != before && !self.volume_drag) {
            if let Some(p) = prefs_path() {
                if let Some(dir) = p.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                if let Err(e) = std::fs::write(p, after) {
                    eprintln!("couldn't save preferences: {e}");
                }
            }
        }
        task
    }

    fn handle(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Go(route) => {
                // Search lives on Home (the search bar), so Search just goes there.
                let route = if route == Route::Search {
                    Route::Home
                } else {
                    route
                };
                let moved = self.history.push(route);
                self.navigate(moved, 1.0);
                if moved {
                    return self.on_enter();
                }
            }
            Msg::Back => {
                // An open playlist is one level deep: Back closes it first.
                if self.detail_open() {
                    self.open_playlist = None;
                    self.open_featured = None;
                    return Task::none();
                }
                let moved = self.history.back();
                self.navigate(moved, -1.0);
                if moved {
                    return self.on_enter();
                }
            }
            Msg::Forward => {
                let moved = self.history.forward();
                self.navigate(moved, 1.0);
                if moved {
                    return self.on_enter();
                }
            }
            Msg::ToggleNormalize => {
                self.normalize = !self.normalize;
                self.apply_audio();
            }
            Msg::EqBand(i, db) => {
                if let Some(g) = self.eq.get_mut(i) {
                    *g = db;
                }
                self.apply_audio();
            }
            Msg::EqPreset(gains) => {
                self.eq = gains;
                self.apply_audio();
            }
            Msg::SetDevice(name) => {
                self.device = name;
                self.open_player();
            }
            Msg::RefreshDevices => self.devices = output_devices(),
            Msg::DownloadMissing => {
                let LibState::Ready(v) = &self.library else {
                    return Task::none();
                };
                let ids: Vec<String> = v
                    .iter()
                    .filter(|l| l.status == DownloadStatus::Error)
                    .map(|l| l.song.youtube_id.clone())
                    .collect();
                let c = self.net.clone();
                return Task::perform(
                    async move { c.download_all(ids).await },
                    Msg::MissingQueued,
                );
            }
            Msg::MissingQueued(r) => {
                if let Err(e) = r {
                    if self.session_lost(&e) {
                        return Task::none();
                    }
                    eprintln!("download: {e}");
                }
                return self.load_library();
            }
            Msg::ClearArtwork => {
                // Only the files HALO cached; the folder itself stays.
                let ok = match std::fs::read_dir(lb_net::default_cover_dir()) {
                    Ok(dir) => dir
                        .flatten()
                        .map(|f| f.path())
                        .filter(|p| p.is_file())
                        .fold(true, |ok, p| std::fs::remove_file(p).is_ok() && ok),
                    Err(e) => e.kind() == std::io::ErrorKind::NotFound,
                };
                self.artwork_note = Some(if ok {
                    "Cleared. Covers download again when needed."
                } else {
                    "Some files couldn't be removed"
                });
            }
            Msg::ToggleTheme => {
                self.mode = match self.mode {
                    Mode::Light => Mode::Dark,
                    Mode::Dark => Mode::Light,
                };
            }
            Msg::Frame(now) => {
                let dt = self
                    .last
                    .map(|l| now.saturating_duration_since(l).as_secs_f32())
                    .unwrap_or(1.0 / 60.0)
                    .min(0.05);
                self.last = Some(now);
                self.slide.step(dt);
            }
            Msg::LavaTick(now) => {
                let target = self
                    .current
                    .as_ref()
                    .and_then(|s| self.palettes.get(&s.cover))
                    .copied()
                    .unwrap_or_else(lava::default_palette);
                self.lava.tick(now, self.playing, target);
            }
            Msg::Resized(size) => self.win = size,
            Msg::Genre(i) => {
                if i != self.genre {
                    self.genre = i;
                    return self.load_shelves();
                }
            }

            // ----- playback -----
            Msg::TogglePlay => {
                if self.current.is_some() {
                    self.playing = !self.playing;
                    if let Some(p) = &self.player {
                        if self.playing {
                            p.resume();
                        } else {
                            p.pause();
                        }
                    }
                    if self.playing {
                        return self.start_tick();
                    }
                }
            }
            Msg::Hover(id) => {
                if !self.preload {
                    return Task::none();
                }
                let now = std::time::Instant::now();
                let should_fire = match &self.pending_prefetch {
                    Some((prev_id, at)) if prev_id == &id => {
                        at.elapsed() >= std::time::Duration::from_millis(600)
                            && self.last_prefetched_id.as_deref() != Some(id.as_str())
                    }
                    _ => {
                        self.pending_prefetch = Some((id.clone(), now));
                        false
                    }
                };

                if should_fire {
                    if let Some(p) = &self.player {
                        p.prefetch(&id);
                        self.last_prefetched_id = Some(id);
                    }
                    self.pending_prefetch = None;
                }
            }
            Msg::Tick => {
                let mut extra: Task<Msg> = Task::none();
                let ended = self.player.as_ref().map_or(false, |p| p.take_ended());
                if ended {
                    let failed = self.player.as_ref().and_then(|p| p.last_error());
                    if let Some(e) = failed {
                        eprintln!("playback failed: {e}");
                        self.playing = false;
                    } else if let Some(next) = self.queue.advance(true).cloned() {
                        extra = self.start(next);
                    } else {
                        self.playing = false;
                    }
                }
                if self.playing {
                    return Task::batch([
                        extra,
                        Task::perform(lb_net::sleep_ms(250), |_| Msg::Tick),
                    ]);
                }
                self.tick_running = false;
                return extra;
            }
            Msg::Next => {
                if let Some(s) = self.queue.advance(false).cloned() {
                    return self.start(s);
                }
            }
            Msg::Prev => {
                let pos = self.player.as_ref().map_or(0.0, |p| p.position_secs());
                if pos > 3.0 {
                    if let Some(p) = &self.player {
                        p.seek(0.0);
                    }
                } else if let Some(s) = self.queue.previous().cloned() {
                    return self.start(s);
                } else if let Some(p) = &self.player {
                    p.seek(0.0);
                }
            }
            Msg::ToggleShuffle => {
                self.shuffle = !self.shuffle;
                self.queue.set_shuffle(self.shuffle);
            }
            Msg::ToggleRepeat => {
                self.repeat = match self.repeat {
                    Repeat::Off => Repeat::All,
                    Repeat::All => Repeat::One,
                    Repeat::One => Repeat::Off,
                };
                self.queue.set_repeat(self.repeat);
            }
            Msg::SeekChange(v) => self.seek_drag = Some(v),
            Msg::SeekRelease => {
                if let (Some(v), Some(p)) = (self.seek_drag.take(), &self.player) {
                    let dur = p.duration_secs();
                    if dur > 0.0 {
                        p.seek(v as f64 * dur);
                    }
                }
            }
            Msg::Volume(v) => {
                self.volume = v;
                self.volume_drag = true;
                if let Some(p) = &self.player {
                    p.set_volume(v / 100.0);
                }
            }
            // Speaker button: half -> mute -> full -> half.
            Msg::CycleVolume => {
                let v = if self.volume <= 0.5 {
                    100.0
                } else if self.volume >= 99.5 {
                    50.0
                } else {
                    0.0
                };
                self.volume = v;
                if let Some(p) = &self.player {
                    p.set_volume(v / 100.0);
                }
            }
            Msg::VolumeEnter => {
                self.volume_hover = true;
                self.show_volume = true;
                self.volume_gen += 1;
            }
            Msg::VolumeLeave => {
                self.volume_hover = false;
                self.volume_gen += 1;
                let g = self.volume_gen;
                return Task::perform(lb_net::sleep_ms(250), move |_| Msg::VolumeHide(g));
            }
            Msg::VolumeHide(g) => {
                if g == self.volume_gen && !self.volume_hover && !self.volume_drag {
                    self.show_volume = false;
                }
            }
            Msg::VolumeRelease => {
                self.volume_drag = false;
                if !self.volume_hover {
                    self.volume_gen += 1;
                    let g = self.volume_gen;
                    return Task::perform(lb_net::sleep_ms(250), move |_| Msg::VolumeHide(g));
                }
            }
            Msg::ToggleQueue => self.show_queue = !self.show_queue,
            Msg::ToggleExpand => {
                self.expanded = !self.expanded;
                return self.ensure_lyrics();
            }
            Msg::LyricsLoaded(id, r) => {
                let st = match r {
                    Ok(Some(l)) => LyricsState::Ready(l),
                    Ok(None) => LyricsState::Missing,
                    Err(e) => LyricsState::Failed(e.0),
                };
                self.lyrics.insert(id, st);
            }
            Msg::Collapse => {
                self.expanded = false;
                self.picker = None;
                self.show_accounts = false;
                self.naming_playlist = false;
                self.new_playlist.clear();
            }
            Msg::JumpTo(pos) => {
                if let Some(s) = self.queue.jump(pos).cloned() {
                    return self.start(s);
                }
            }
            Msg::Play(song) => {
                let list = self.context_songs(&song);
                let idx = list.iter().position(|s| s.id == song.id).unwrap_or(0);
                self.queue.set(list, idx);
                return self.start(song);
            }

            // ----- library -----
            Msg::LibraryLoaded(r) => match r {
                Ok(mut songs) => {
                    songs.sort_by(|a, b| b.saved_at.cmp(&a.saved_at));
                    let covers: Vec<Song> = songs.iter().map(|l| l.song.clone()).collect();
                    let busy = songs
                        .iter()
                        .any(|l| l.status == DownloadStatus::Downloading);
                    self.library = LibState::Ready(songs);
                    let mut tasks = vec![self.request_covers(&covers)];
                    if busy
                        && !self.lib_polling
                        && matches!(self.history.current(), Route::Library | Route::Settings)
                    {
                        self.lib_polling = true;
                        tasks.push(Task::perform(lb_net::sleep_ms(2000), |_| Msg::LibraryPoll));
                    }
                    return Task::batch(tasks);
                }
                Err(e) => {
                    if self.session_lost(&e) {
                        return Task::none();
                    }
                    self.library = LibState::Failed(e.0);
                }
            },
            Msg::LibraryPoll => {
                self.lib_polling = false;
                if matches!(self.history.current(), Route::Library | Route::Settings) {
                    return self.load_library();
                }
            }
            Msg::Download(song) => {
                let c = self.net.clone();
                let id = song.youtube_id.clone();
                return Task::perform(async move { c.download(&id).await }, Msg::Downloaded);
            }
            Msg::Downloaded(r) => {
                if let Err(e) = &r {
                    eprintln!("download failed: {e}");
                }
                return self.load_library();
            }
            Msg::DeleteSong(id) => {
                if let LibState::Ready(v) = &mut self.library {
                    v.retain(|l| l.song.youtube_id != id);
                }
                let c = self.net.clone();
                return Task::perform(async move { c.delete(&id).await }, Msg::Deleted);
            }
            Msg::Deleted(r) => {
                if let Err(e) = &r {
                    eprintln!("delete failed: {e}");
                }
                return self.load_library();
            }
            Msg::PlayLibrary => {
                let list = self.ready_library_songs();
                if let Some(first) = list.first().cloned() {
                    self.queue.set(list, 0);
                    return self.start(first);
                }
            }

            // ----- auth -----
            Msg::Noop => {}
            Msg::AuthEmail(v) => self.auth_email = v,
            Msg::AuthPassword(v) => self.auth_password = v,
            Msg::AuthToggleMode => {
                self.auth_signup = !self.auth_signup;
                self.auth_error = None;
                self.auth_notice = None;
            }
            Msg::AuthSubmit => {
                if self.auth_busy {
                    return Task::none();
                }
                let email = self.auth_email.trim().to_string();
                if email.is_empty() || self.auth_password.is_empty() {
                    self.auth_error = Some("Enter your email and password.".into());
                    return Task::none();
                }
                if self.auth_signup && self.auth_password.len() < 6 {
                    self.auth_error = Some("Password must be at least 6 characters.".into());
                    return Task::none();
                }
                self.auth_busy = true;
                self.auth_error = None;
                self.auth_notice = None;
                let c = self.net.clone();
                let pw = self.auth_password.clone();
                let signup = self.auth_signup;
                return Task::perform(
                    async move {
                        if signup {
                            c.sign_up(&email, &pw).await
                        } else {
                            c.sign_in_password(&email, &pw).await.map(Some)
                        }
                    },
                    Msg::AuthDone,
                );
            }
            Msg::AuthGoogle => {
                if self.auth_busy {
                    return Task::none();
                }
                self.auth_busy = true;
                self.auth_error = None;
                self.auth_notice = Some("Finish signing in in your browser\u{2026}".into());
                let c = self.net.clone();
                return Task::perform(
                    async move { c.sign_in_google().await.map(Some) },
                    Msg::AuthDone,
                );
            }
            Msg::AuthDone(r) => {
                self.auth_busy = false;
                match r {
                    Ok(Some(_)) => {
                        self.signed_in = true;
                        self.auth_password.clear();
                        self.auth_error = None;
                        self.auth_notice = None;
                        return self.account_tasks();
                    }
                    Ok(None) => {
                        self.auth_signup = false;
                        self.auth_password.clear();
                        self.auth_notice = Some(
                            "Account created. Check your email to confirm it, then sign in.".into(),
                        );
                    }
                    Err(e) => {
                        self.auth_notice = None;
                        self.auth_error = Some(e.0);
                    }
                }
            }
            Msg::SignOut => {
                self.net.sign_out();
                self.leave_account();
            }
            Msg::AddAccount => self.leave_account(),
            Msg::CancelAddAccount => {
                self.signed_in = true;
                return self.account_tasks();
            }
            Msg::ToggleAccounts => {
                self.accounts = self.net.accounts();
                self.show_accounts = !self.show_accounts;
            }
            Msg::SwitchAccount(id) => {
                self.leave_account();
                let c = self.net.clone();
                return Task::perform(async move { c.switch_to(id).await }, Msg::Switched);
            }
            Msg::Switched(ok) => {
                if ok {
                    self.signed_in = true;
                    return self.account_tasks();
                }
                self.auth_error = Some("Couldn't switch. Please sign in again.".into());
            }
            Msg::ReloadAccount => return self.account_tasks(),
            Msg::Me(r) => match r {
                Ok(p) => {
                    let url = p.avatar_url.clone();
                    self.profile = Some(p);
                    if let Some(u) = url {
                        return self.request_cover_urls(vec![u]);
                    }
                }
                Err(e) => {
                    if !self.session_lost(&e) {
                        eprintln!("profile: {e}");
                    }
                }
            },

            // ----- playlists -----
            Msg::PlaylistsLoaded(r) => match r {
                Ok(v) => {
                    let songs: Vec<Song> = v
                        .iter()
                        .flat_map(|p| p.songs.iter().cloned())
                        .take(100)
                        .collect();
                    self.playlists = PlaylistsState::Ready(v);
                    return self.request_covers(&songs);
                }
                Err(e) => {
                    if !self.session_lost(&e) {
                        self.playlists = PlaylistsState::Failed(e.0);
                    }
                }
            },
            Msg::NewPlaylistName(v) => self.new_playlist = v,
            Msg::ToggleNewPlaylist => {
                self.naming_playlist = !self.naming_playlist;
                self.new_playlist.clear();
                if self.naming_playlist {
                    return iced::widget::operation::focus("new-playlist-name");
                }
            }
            Msg::SetDark(dark) => self.mode = if dark { Mode::Dark } else { Mode::Light },
            Msg::ToggleReduceMotion => self.reduce_motion = !self.reduce_motion,
            Msg::TogglePreload => self.preload = !self.preload,
            Msg::SetRepeat(n) => {
                self.repeat = repeat_from(n);
                self.queue.set_repeat(self.repeat);
            }
            Msg::SetStart(r) => self.start_route = r,
            Msg::ConfirmClearDownloads(on) => self.confirm_clear = on,
            Msg::ClearDownloads => {
                let ids: Vec<String> = match &self.library {
                    LibState::Ready(v) => v.iter().map(|l| l.song.youtube_id.clone()).collect(),
                    _ => Vec::new(),
                };
                self.confirm_clear = false;
                self.clearing = true;
                self.clear_failed = false;
                let c = self.net.clone();
                return Task::perform(
                    async move {
                        let mut ok = true;
                        for id in ids {
                            ok &= c.delete(&id).await.is_ok();
                        }
                        ok
                    },
                    Msg::DownloadsCleared,
                );
            }
            Msg::DownloadsCleared(ok) => {
                self.clearing = false;
                self.clear_failed = !ok;
                return self.load_library();
            }
            Msg::CreatePlaylist => {
                let name = self.new_playlist.trim().to_string();
                if name.is_empty() {
                    return Task::none();
                }
                self.new_playlist.clear();
                self.naming_playlist = false;
                let c = self.net.clone();
                return Task::perform(
                    async move { c.create_playlist(&name).await.map(|_| ()) },
                    Msg::PlaylistOp,
                );
            }
            Msg::DeletePlaylist(id) => {
                if let PlaylistsState::Ready(v) = &mut self.playlists {
                    v.retain(|p| p.id != id);
                }
                if self.open_playlist.as_deref() == Some(id.as_str()) {
                    self.open_playlist = None;
                }
                let c = self.net.clone();
                return Task::perform(async move { c.delete_playlist(&id).await }, Msg::PlaylistOp);
            }
            Msg::OpenPlaylist(id) => self.open_playlist = Some(id),
            Msg::PlayPlaylist(id, idx) => {
                let list = match &self.playlists {
                    PlaylistsState::Ready(v) => {
                        v.iter().find(|p| p.id == id).map(|p| p.songs.clone())
                    }
                    _ => None,
                };
                if let Some(list) = list {
                    if let Some(song) = list.get(idx).cloned() {
                        self.queue.set(list, idx);
                        return self.start(song);
                    }
                }
            }
            Msg::RemoveFromPlaylist(pl, yt) => {
                if let PlaylistsState::Ready(v) = &mut self.playlists {
                    if let Some(p) = v.iter_mut().find(|p| p.id == pl) {
                        p.songs.retain(|s| s.youtube_id != yt);
                    }
                }
                let c = self.net.clone();
                return Task::perform(
                    async move { c.remove_song(&pl, &yt).await },
                    Msg::PlaylistOp,
                );
            }
            Msg::PlaylistOp(r) => {
                if let Err(e) = r {
                    if self.session_lost(&e) {
                        return Task::none();
                    }
                    eprintln!("playlist: {e}");
                }
                return self.load_playlists();
            }
            Msg::OpenPicker(song) => self.picker = Some(song),
            Msg::ClosePicker => self.picker = None,
            Msg::AddToPlaylist(id) => {
                if let Some(song) = self.picker.take() {
                    let c = self.net.clone();
                    return Task::perform(
                        async move { c.add_song(&id, &song).await },
                        Msg::PlaylistOp,
                    );
                }
            }

            // ----- featured -----
            Msg::FeaturedLoaded(r) => match r {
                Ok(v) => {
                    let firsts: Vec<Song> =
                        v.iter().filter_map(|p| p.songs.first().cloned()).collect();
                    self.featured = v;
                    return self.request_covers(&firsts);
                }
                Err(e) => eprintln!("featured: {e}"),
            },
            Msg::OpenFeatured(id) => {
                let songs = self.featured_by_id(&id).map(|p| p.songs.clone());
                self.open_featured = Some(id);
                self.featured_note = None;
                if let Some(songs) = songs {
                    return self.request_covers(&songs);
                }
            }
            Msg::PlayFeatured(id, idx) => {
                if let Some(list) = self.featured_by_id(&id).map(|p| p.songs.clone()) {
                    if let Some(song) = list.get(idx).cloned() {
                        self.queue.set(list, idx);
                        return self.start(song);
                    }
                }
            }
            Msg::SaveFeatured(id) => {
                if let Some(pl) = self.featured_by_id(&id).cloned() {
                    self.featured_note = Some("Saving\u{2026}".into());
                    let c = self.net.clone();
                    return Task::perform(
                        async move { c.save_playlist(&pl.name, &pl.songs).await },
                        Msg::FeaturedSaved,
                    );
                }
            }
            Msg::FeaturedSaved(r) => match r {
                Ok(()) => {
                    self.featured_note = Some("Saved to your playlists.".into());
                    return self.load_playlists();
                }
                Err(e) => {
                    if !self.session_lost(&e) {
                        self.featured_note = Some(format!("Couldn't save: {e}"));
                    }
                }
            },
            Msg::DownloadFeatured(id) => {
                if let Some(pl) = self.featured_by_id(&id) {
                    let ids: Vec<String> = pl.songs.iter().map(|s| s.youtube_id.clone()).collect();
                    self.featured_note = Some("Adding to downloads\u{2026}".into());
                    let c = self.net.clone();
                    return Task::perform(
                        async move { c.download_all(ids).await },
                        Msg::FeaturedQueued,
                    );
                }
            }
            Msg::FeaturedQueued(r) => match r {
                Ok(()) => {
                    self.featured_note =
                        Some("Downloading. Progress shows in your Library.".into());
                    return self.load_library();
                }
                Err(e) => {
                    if !self.session_lost(&e) {
                        self.featured_note = Some(format!("Couldn't download: {e}"));
                    }
                }
            },

            // ----- recently played -----
            Msg::RecentLoaded(r) => match r {
                Ok(v) => {
                    let songs = v.clone();
                    self.recent = RecentState::Ready(v);
                    return self.request_covers(&songs);
                }
                Err(e) => {
                    if !self.session_lost(&e) {
                        self.recent = RecentState::Failed(e.0);
                    }
                }
            },
            Msg::ClearRecent => {
                self.recent = RecentState::Ready(Vec::new());
                let c = self.net.clone();
                return Task::perform(async move { c.clear_recent().await }, Msg::Played);
            }
            Msg::Played(r) => {
                if let Err(e) = r {
                    if !self.session_lost(&e) {
                        eprintln!("recent: {e}");
                    }
                }
            }

            // ----- window -----
            Msg::Drag => return window::latest().and_then(window::drag),
            Msg::Minimize => return window::latest().and_then(|id| window::minimize(id, true)),
            Msg::ToggleMaximize => return window::latest().and_then(window::toggle_maximize),
            Msg::Close => return window::latest().and_then(window::close),

            // ----- network -----
            Msg::Health(r) => self.server_ok = Some(r.is_ok()),
            Msg::Retry => {
                return Task::batch([self.ping(), self.load_shelves(), self.load_library()])
            }

            Msg::SearchInput(q) => {
                self.query = q;
                self.search_gen += 1;
                if self.query.trim().is_empty() {
                    self.search = SearchState::Idle;
                    return Task::none();
                }
                let g = self.search_gen;
                return Task::perform(
                    async move {
                        lb_net::sleep_ms(SEARCH_DEBOUNCE_MS).await;
                        g
                    },
                    Msg::SearchDebounced,
                );
            }
            Msg::ClearSearch => {
                self.query.clear();
                self.search_gen += 1;
                self.search = SearchState::Idle;
            }
            Msg::SearchDebounced(g) => {
                // Superseded by a newer keystroke (or cleared): drop it.
                if g != self.search_gen || self.query.trim().is_empty() {
                    return Task::none();
                }
                self.search = SearchState::Loading;
                let c = self.net.clone();
                let q = self.query.trim().to_string();
                return Task::perform(async move { c.search(&q, 24).await }, move |r| {
                    Msg::SearchDone(g, r)
                });
            }
            Msg::SearchDone(g, r) => {
                if g != self.search_gen {
                    return Task::none();
                }
                match r {
                    Ok(songs) => {
                        self.search = SearchState::Ready(songs.clone());
                        return self.request_covers(&songs);
                    }
                    Err(e) => self.search = SearchState::Failed(e.0),
                }
            }
            Msg::ShelfLoaded(epoch, id, result) => {
                // The chip changed while this was in flight.
                if epoch != self.epoch {
                    return Task::none();
                }
                let Some(shelf) = self.shelves.iter_mut().find(|s| s.plan.id == id) else {
                    return Task::none();
                };
                let key = format!("{}:{}", id, shelf.plan.queries.len());
                match result {
                    Ok(mut songs) => {
                        songs.truncate(SHELF_MAX_SONGS);
                        shelf.state = ShelfState::Ready(songs.clone());
                        self.shelf_cache.insert(key, songs.clone());
                        return self.request_covers(&songs);
                    }
                    Err(e) => shelf.state = ShelfState::Failed(e.0),
                }
            }
            Msg::CoverLoaded(url, r) => {
                let cover = match r {
                    Ok(img) => {
                        self.palettes.insert(
                            url.clone(),
                            lava::extract_palette(&img.rgba, img.width, img.height),
                        );
                        Cover::Ready(image::Handle::from_rgba(
                            img.width,
                            img.height,
                            img.rgba.clone(),
                        ))
                    }
                    Err(_) => Cover::Failed,
                };
                self.covers.insert(url, cover);
            }
        }
        Task::none()
    }

    /// ~30 fps clock for the Now Playing background. Idle (zero CPU) when the view is closed,
    /// or when paused with no colour fade left to finish.
    fn lava_subscription(&self) -> Subscription<Msg> {
        if self.expanded && !self.reduce_motion && (self.playing || self.lava.fading()) {
            iced::time::every(std::time::Duration::from_millis(33)).map(Msg::LavaTick)
        } else {
            Subscription::none()
        }
    }

    // Frames are requested only while the page spring is moving: zero idle CPU.
    fn subscription(&self) -> Subscription<Msg> {
        let base = Subscription::batch([
            event::listen_with(on_event),
            window::resize_events().map(|(_, size)| Msg::Resized(size)),
        ]);
        let frames = if self.slide.is_animating() {
            Subscription::batch([base, window::frames().map(Msg::Frame)])
        } else {
            base
        };
        Subscription::batch([frames, self.lava_subscription()])
    }

    fn theme(&self) -> Theme {
        match self.mode {
            Mode::Light => Theme::Light,
            Mode::Dark => Theme::Dark,
        }
    }

    fn view(&self) -> Element<'_, Msg> {
        let t = Tokens::for_theme(self.mode);

        if !self.signed_in {
            return self.login(t);
        }

        // Full-screen Now Playing replaces the whole window (it has its own window controls).
        if self.expanded {
            return self.now_playing(t);
        }

        let main_w = (self.win.width - SLOT_W).max(320.0);

        // Layer order matters: each glass panel blurs everything below it.
        let main = stack![
            self.page(t, main_w),
            // Solid strip in the page colour: no boxed-in top bar.
            container(gap(Length::Fill, Length::Fill))
                .width(Length::Fill)
                .height(TOOLBAR_H)
                .style(fill_bg(col(t.background))),
            self.toolbar(t),
            self.player_layer(t, main_w),
            self.volume_layer(t, main_w),
            self.playlist_fab(t),
            self.queue_panel(t),
            self.picker_layer(t),
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        let shell = container(row![self.sidebar(t), main])
            .width(Length::Fill)
            .height(Length::Fill)
            .style(fill_bg(col(t.background)));

        // Above the whole window, so the sidebar dims with everything else.
        stack![shell, self.playlist_modal(t), self.accounts_modal(t)]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    // ---------- sign-in ----------

    fn login(&self, t: Tokens) -> Element<'_, Msg> {
        let signup = self.auth_signup;
        let busy = self.auth_busy;
        let mark = match self.mode {
            Mode::Dark => &self.logo_white,
            Mode::Light => &self.logo_black,
        };
        let logo = image(mark.clone()).width(LOGO_W * 1.4).height(LOGO_H * 1.4);

        let email = text_input("Email", &self.auth_email)
            .on_input(Msg::AuthEmail)
            .on_submit(Msg::AuthSubmit)
            .size(14)
            .font(body(500))
            .padding(pad(12.0, 16.0, 12.0, 16.0))
            .width(Length::Fill)
            .style(field_style(t));
        let password = text_input(
            if signup {
                "Password (min. 6 characters)"
            } else {
                "Password"
            },
            &self.auth_password,
        )
        .on_input(Msg::AuthPassword)
        .on_submit(Msg::AuthSubmit)
        .secure(true)
        .size(14)
        .font(body(500))
        .padding(pad(12.0, 16.0, 12.0, 16.0))
        .width(Length::Fill)
        .style(field_style(t));

        let mut form = Column::new().spacing(12).width(Length::Fill);
        form = form.push(
            column![
                text(if signup { "Create account" } else { "Sign in" })
                    .size(28)
                    .font(display(800))
                    .color(col(t.label)),
                text(if signup {
                    "Join and start building your sound."
                } else {
                    "Welcome back. Your music is waiting."
                })
                .size(ty::CALLOUT.size)
                .font(body(400))
                .color(col(t.secondary_label)),
            ]
            .spacing(4),
        );
        if let Some(e) = &self.auth_error {
            form = form.push(
                container(
                    text(e.clone())
                        .size(ty::CALLOUT.size)
                        .font(body(500))
                        .color(Color::from_rgb8(0xFC, 0xA5, 0xA5)),
                )
                .width(Length::Fill)
                .padding(pad(10.0, 14.0, 10.0, 14.0))
                .style(card_style(
                    Color::from_rgba8(255, 68, 102, 0.10),
                    Color::from_rgba8(255, 68, 102, 0.25),
                    12.0,
                )),
            );
        }
        if let Some(n) = &self.auth_notice {
            form = form.push(
                text(n.clone())
                    .size(ty::CALLOUT.size)
                    .font(body(500))
                    .color(col(t.accent_bright)),
            );
        }
        form = form.push(email).push(password);
        form = form.push(accent_button(
            t,
            if busy {
                "Please wait\u{2026}"
            } else if signup {
                "Create account"
            } else {
                "Sign in"
            },
            (!busy).then_some(Msg::AuthSubmit),
        ));
        form = form.push(
            container(
                text("or")
                    .size(ty::CAPTION.size)
                    .font(body(500))
                    .color(col(t.tertiary_label)),
            )
            .center_x(Length::Fill),
        );
        form = form.push(outline_button(
            t,
            "Continue with Google",
            (!busy).then_some(Msg::AuthGoogle),
        ));
        form = form.push(
            container(
                button(
                    text(if signup {
                        "Already have an account? Sign in"
                    } else {
                        "No account? Sign up"
                    })
                    .size(ty::CALLOUT.size)
                    .font(body(600))
                    .color(col(t.accent_bright)),
                )
                .padding(pad(6.0, 10.0, 6.0, 10.0))
                .style(ghost(t))
                .on_press(Msg::AuthToggleMode),
            )
            .center_x(Length::Fill),
        );

        for a in &self.accounts {
            form = form.push(outline_button(
                t,
                &format!("Continue as {}", a.email),
                (!busy).then(|| Msg::SwitchAccount(a.id.clone())),
            ));
        }
        // Still holding a session means we got here through "Add account".
        if self.net.session().is_some() {
            form = form.push(outline_button(
                t,
                "Cancel",
                (!busy).then_some(Msg::CancelAddAccount),
            ));
        }

        let card = container(
            column![container(logo).center_x(Length::Fill), form]
                .spacing(24)
                .width(Length::Fill),
        )
        .width(400)
        .padding(32)
        .style(card_style(rgba(t.surface), rgba(t.separator), 24.0));

        let bar = mouse_area(
            row![gap(Length::Fill, Length::Shrink), window_controls(t)].height(TOOLBAR_H),
        )
        .on_press(Msg::Drag)
        .on_double_click(Msg::ToggleMaximize);

        stack![
            container(row![])
                .width(Length::Fill)
                .height(Length::Fill)
                .style(fill_bg(col(t.background))),
            container(row![])
                .width(Length::Fill)
                .height(Length::Fill)
                .style(fill_bg(with_alpha(col(t.accent), 0.10))),
            column![bar, container(card).center(Length::Fill)]
                .width(Length::Fill)
                .height(Length::Fill),
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    // ---------- playlists ----------

    fn playlists_page(&self, t: Tokens, main_w: f32, p: f32) -> Element<'_, Msg> {
        let list = match &self.playlists {
            PlaylistsState::Loading => return grid_skeleton(t, main_w, 2, p),
            PlaylistsState::Failed(e) => {
                return retry_row(
                    t,
                    format!("Couldn't load your playlists: {e}"),
                    Msg::ReloadAccount,
                )
            }
            PlaylistsState::Ready(v) => v,
        };

        if let Some(pl) = self
            .open_featured
            .as_deref()
            .and_then(|id| self.featured_by_id(id))
        {
            return self.featured_detail(t, pl);
        }

        if let Some(id) = &self.open_playlist {
            if let Some(pl) = list.iter().find(|x| &x.id == id) {
                return self.playlist_detail(t, pl);
            }
        }

        let mut page = Column::new().spacing(32);
        if let Some(first) = self.featured.first() {
            page = page.push(self.spotlight(t, first));
        }
        if self.featured.len() > 1 {
            let mut grid = Column::new().spacing(22);
            for chunk in self.featured[1..].chunks(grid_cols(main_w)) {
                let mut r = Row::new().spacing(GUT);
                for pl in chunk {
                    r = r.push(self.featured_card(t, pl));
                }
                grid = grid.push(r);
            }
            page = page.push(column![section_title(t, "More to explore"), grid].spacing(14));
        }

        let mut mine = Column::new()
            .spacing(14)
            .push(section_title(t, "Your playlists"));
        if list.is_empty() {
            mine = mine.push(
                text("Make one, then tap + on any song to add it.")
                    .size(ty::CALLOUT.size)
                    .font(body(400))
                    .color(col(t.secondary_label)),
            );
        }
        for chunk in list.chunks(grid_cols(main_w)) {
            let mut r = Row::new().spacing(GUT);
            for pl in chunk {
                r = r.push(self.playlist_card(t, pl));
            }
            mine = mine.push(r);
        }
        page.push(mine).into()
    }

    /// Floating "New playlist" button on the Playlists page; it opens `playlist_modal`.
    fn playlist_fab(&self, t: Tokens) -> Element<'_, Msg> {
        if self.history.current() != Route::Playlists
            || self.detail_open()
            || !matches!(self.playlists, PlaylistsState::Ready(_))
        {
            return gap(Length::Shrink, Length::Shrink);
        }
        let content: Element<'_, Msg> =
            button(
                row![
                    text("+").size(22).font(body(600)).color(Color::BLACK),
                    text("New playlist")
                        .size(ty::BODY.size)
                        .font(body(600))
                        .color(Color::BLACK),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding(pad(12.0, 22.0, 12.0, 20.0))
            .style(move |_: &Theme, status: button::Status| {
                let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: Some(Background::Color(if hot {
                        col(t.accent_bright)
                    } else {
                        col(t.accent)
                    })),
                    border: Border {
                        radius: 9999.0.into(),
                        ..Border::default()
                    },
                    ..button::Style::default()
                }
            })
            .on_press(Msg::ToggleNewPlaylist)
            .into();
        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::End)
            .align_y(Alignment::End)
            .padding(pad(0.0, 28.0, PLAYER_H + PLAYER_BOTTOM + 16.0, 0.0))
            .into()
    }

    fn accounts_modal(&self, t: Tokens) -> Element<'_, Msg> {
        if !self.show_accounts {
            return gap(Length::Shrink, Length::Shrink);
        }
        let active = self.net.session().map(|s| s.user.id);
        let mut list = Column::new().spacing(6).push(
            text("Accounts")
                .size(22)
                .font(display(800))
                .color(col(t.label)),
        );
        for a in &self.accounts {
            let current = active.as_deref() == Some(a.id.as_str());
            let label = if current {
                format!("{} (current)", a.email)
            } else {
                a.email.clone()
            };
            list = list.push(
                button(text(label).size(14).font(body(600)).color(col(t.label)))
                    .width(Length::Fill)
                    .padding(pad(12.0, 14.0, 12.0, 14.0))
                    .style(ghost(t))
                    .on_press_maybe((!current).then(|| Msg::SwitchAccount(a.id.clone()))),
            );
        }
        list = list.push(accent_button(t, "Add account", Some(Msg::AddAccount)));
        let card = container(list)
            .width(400)
            .padding(24)
            .style(card_style(col(t.background), rgba(t.separator), 20.0));

        iced::widget::opaque(
            mouse_area(
                container(mouse_area(card).on_press(Msg::Noop))
                    .center(Length::Fill)
                    .style(fill_bg(Color::from_rgba(0.0, 0.0, 0.0, 0.65))),
            )
            .on_press(Msg::ToggleAccounts),
        )
    }

    /// Centred "New playlist" dialog over a dimmed window; Esc or a click outside closes it.
    fn playlist_modal(&self, t: Tokens) -> Element<'_, Msg> {
        if !self.naming_playlist {
            return gap(Length::Shrink, Length::Shrink);
        }
        let ready = !self.new_playlist.trim().is_empty();
        let card = container(
            column![
                text("New playlist")
                    .size(22)
                    .font(display(800))
                    .color(col(t.label)),
                text_input("Playlist name\u{2026}", &self.new_playlist)
                    .id("new-playlist-name")
                    .on_input(Msg::NewPlaylistName)
                    .on_submit(Msg::CreatePlaylist)
                    .size(15)
                    .font(body(500))
                    .padding(pad(12.0, 16.0, 12.0, 16.0))
                    .width(Length::Fill)
                    .style(field_style(t)),
                row![
                    gap(Length::Fill, Length::Shrink),
                    outline_button(t, "Cancel", Some(Msg::ToggleNewPlaylist)),
                    accent_button(t, "Create", ready.then_some(Msg::CreatePlaylist)),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            ]
            .spacing(18),
        )
        .width(400)
        .padding(24)
        .style(card_style(col(t.background), rgba(t.separator), 20.0));

        iced::widget::opaque(
            mouse_area(
                container(mouse_area(card).on_press(Msg::Noop))
                    .center(Length::Fill)
                    .style(fill_bg(Color::from_rgba(0.0, 0.0, 0.0, 0.65))),
            )
            .on_press(Msg::ToggleNewPlaylist),
        )
    }

    /// Wide banner for the first featured playlist.
    fn spotlight<'a>(&'a self, t: Tokens, pl: &'a RemotePlaylist) -> Element<'a, Msg> {
        let actions = row![
            accent_button(t, "Play", Some(Msg::PlayFeatured(pl.id.clone(), 0))),
            outline_button(t, "View songs", Some(Msg::OpenFeatured(pl.id.clone()))),
        ];
        container(self.hero(t, pl, actions))
            .width(Length::Fill)
            .padding(20)
            .style(card_style(rgba(t.surface), rgba(t.separator), 22.0))
            .into()
    }

    fn playlist_card(&self, t: Tokens, pl: &RemotePlaylist) -> Element<'_, Msg> {
        let art: Element<'_, Msg> = match pl.songs.first().and_then(|s| self.covers.get(&s.cover)) {
            Some(Cover::Ready(h)) => image(h.clone())
                .width(TILE)
                .height(TILE)
                .border_radius(18.0)
                .into(),
            _ => container(icons::icon(Icon::Playlist, 36.0, col(t.tertiary_label)))
                .center(Length::Fixed(TILE))
                .style(card_style(rgba(t.fill), Color::TRANSPARENT, 18.0))
                .into(),
        };
        let n = pl.songs.len();
        let meta = container(
            column![
                text(pl.name.clone())
                    .size(13)
                    .font(display(700))
                    .wrapping(Wrapping::None)
                    .color(col(t.label)),
                text(format!("{n} {}", if n == 1 { "song" } else { "songs" }))
                    .size(ty::CAPTION.size)
                    .font(body(400))
                    .color(col(t.secondary_label)),
            ]
            .spacing(3),
        )
        .width(Length::Fill)
        .clip(true)
        .padding(pad(10.0, 2.0, 0.0, 2.0));

        let del = button(
            container(icons::icon(Icon::Trash, 14.0, col(t.tertiary_label))).center(Length::Fill),
        )
        .width(28)
        .height(28)
        .padding(0)
        .style(ghost(t))
        .on_press(Msg::DeletePlaylist(pl.id.clone()));

        let plain = |_: &Theme, _: button::Status| button::Style::default();
        let art_btn = button(art)
            .padding(0)
            .style(plain)
            .on_press(Msg::OpenPlaylist(pl.id.clone()));
        let meta_btn = button(meta)
            .padding(0)
            .width(Length::Fill)
            .style(plain)
            .on_press(Msg::OpenPlaylist(pl.id.clone()));
        let foot = row![meta_btn, container(del).padding(pad(6.0, 0.0, 0.0, 0.0))]
            .width(TILE)
            .align_y(Alignment::Start);
        column![art_btn, foot].into()
    }

    fn detail_open(&self) -> bool {
        self.history.current() == Route::Playlists
            && (self.open_playlist.is_some() || self.open_featured.is_some())
    }

    /// Large cover, name, length and actions at the top of an open playlist.
    fn hero<'a>(
        &'a self,
        t: Tokens,
        pl: &'a RemotePlaylist,
        actions: Row<'a, Msg>,
    ) -> Element<'a, Msg> {
        let art: Element<'a, Msg> = match pl.songs.first().and_then(|s| self.covers.get(&s.cover)) {
            Some(Cover::Ready(h)) => image(h.clone())
                .width(200)
                .height(200)
                .border_radius(18.0)
                .into(),
            _ => container(icons::icon(Icon::Playlist, 48.0, col(t.tertiary_label)))
                .center(Length::Fixed(200.0))
                .style(card_style(rgba(t.fill), Color::TRANSPARENT, 18.0))
                .into(),
        };
        let n = pl.songs.len();
        let secs: u64 = pl.songs.iter().map(|s| s.duration_secs as u64).sum();
        let mins = secs / 60;
        let length = if mins >= 60 {
            format!("{} hr {} min", mins / 60, mins % 60)
        } else {
            format!("{mins} min")
        };
        let info = column![
            text(pl.name.clone())
                .size(34)
                .font(display(800))
                .color(col(t.label)),
            text(format!(
                "{n} {} \u{00B7} {length}",
                if n == 1 { "song" } else { "songs" }
            ))
            .size(ty::CALLOUT.size)
            .font(body(500))
            .color(col(t.secondary_label)),
            gap(Length::Shrink, Length::Fixed(6.0)),
            actions.spacing(10),
        ]
        .spacing(8)
        .width(Length::Fill);
        row![art, info].spacing(24).align_y(Alignment::End).into()
    }

    fn playlist_detail<'a>(&'a self, t: Tokens, pl: &'a RemotePlaylist) -> Element<'a, Msg> {
        let n = pl.songs.len();
        let actions = row![
            accent_button(
                t,
                "Play all",
                (n > 0).then(|| Msg::PlayPlaylist(pl.id.clone(), 0)),
            ),
            outline_button(
                t,
                "Delete playlist",
                Some(Msg::DeletePlaylist(pl.id.clone()))
            ),
        ];
        let body_el: Element<'_, Msg> = if n == 0 {
            text("Empty. Tap + on any song to add it here.")
                .size(ty::CALLOUT.size)
                .font(body(400))
                .color(col(t.secondary_label))
                .into()
        } else {
            self.track_rows(
                t,
                &pl.songs,
                |i| Msg::PlayPlaylist(pl.id.clone(), i),
                Some(&pl.id),
            )
        };
        column![self.hero(t, pl, actions), body_el]
            .spacing(24)
            .width(Length::Fill)
            .into()
    }

    fn track_rows(
        &self,
        t: Tokens,
        songs: &[Song],
        play: impl Fn(usize) -> Msg,
        remove_from: Option<&str>,
    ) -> Element<'_, Msg> {
        let mut rows = Column::new().spacing(4);
        for (i, s) in songs.iter().enumerate() {
            let cover: Element<'_, Msg> = match self.covers.get(&s.cover) {
                Some(Cover::Ready(h)) => image(h.clone())
                    .width(40)
                    .height(40)
                    .border_radius(8.0)
                    .into(),
                _ => container(row![])
                    .width(40)
                    .height(40)
                    .style(card_style(rgba(t.fill), Color::TRANSPARENT, 8.0))
                    .into(),
            };
            let (title, artist) = split_title(&s.name, &s.artist);
            let active = self.current.as_ref().is_some_and(|c| c.id == s.id);
            let info = container(
                column![
                    text(title)
                        .size(13)
                        .font(body(600))
                        .wrapping(Wrapping::None)
                        .color(if active {
                            col(t.accent_bright)
                        } else {
                            col(t.label)
                        }),
                    text(artist)
                        .size(11)
                        .font(body(400))
                        .wrapping(Wrapping::None)
                        .color(col(t.secondary_label)),
                ]
                .spacing(2),
            )
            .width(Length::Fill)
            .clip(true);
            let main = button(
                row![
                    container(
                        text(format!("{}", i + 1))
                            .size(11)
                            .font(body(500))
                            .color(col(t.tertiary_label))
                    )
                    .width(22),
                    cover,
                    info,
                    text(s.duration_label())
                        .size(11)
                        .font(body(500))
                        .color(col(t.tertiary_label)),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding(pad(6.0, 10.0, 6.0, 10.0))
            .style(ghost(t))
            .on_press(play(i));
            let mut line = Row::new().align_y(Alignment::Center).push(main);
            if let Some(id) = remove_from {
                line = line.push(
                    button(text("\u{00D7}").size(16).color(col(t.tertiary_label)))
                        .padding(pad(2.0, 10.0, 2.0, 10.0))
                        .style(ghost(t))
                        .on_press(Msg::RemoveFromPlaylist(
                            id.to_string(),
                            s.youtube_id.clone(),
                        )),
                );
            }
            rows = rows.push(line);
        }
        rows.into()
    }

    // ---------- featured ----------

    fn featured_card(&self, t: Tokens, pl: &RemotePlaylist) -> Element<'_, Msg> {
        let art: Element<'_, Msg> = match pl.songs.first().and_then(|s| self.covers.get(&s.cover)) {
            Some(Cover::Ready(h)) => image(h.clone())
                .width(TILE)
                .height(TILE)
                .border_radius(18.0)
                .into(),
            _ => container(icons::icon(Icon::Playlist, 36.0, col(t.tertiary_label)))
                .center(Length::Fixed(TILE))
                .style(card_style(rgba(t.fill), Color::TRANSPARENT, 18.0))
                .into(),
        };
        let meta = column![
            text(pl.name.clone())
                .size(13)
                .font(display(700))
                .wrapping(Wrapping::None)
                .color(col(t.label)),
            text(format!("{} songs", pl.songs.len()))
                .size(ty::CAPTION.size)
                .font(body(400))
                .color(col(t.secondary_label)),
        ]
        .spacing(3);
        button(column![art, container(meta).width(TILE).clip(true)].spacing(10))
            .padding(0)
            .style(|_: &Theme, _: button::Status| button::Style::default())
            .on_press(Msg::OpenFeatured(pl.id.clone()))
            .into()
    }

    fn featured_detail<'a>(&'a self, t: Tokens, pl: &'a RemotePlaylist) -> Element<'a, Msg> {
        let actions = row![
            accent_button(t, "Play all", Some(Msg::PlayFeatured(pl.id.clone(), 0))),
            outline_button(t, "Save", Some(Msg::SaveFeatured(pl.id.clone()))),
            outline_button(
                t,
                "Download all",
                Some(Msg::DownloadFeatured(pl.id.clone()))
            ),
        ];
        let mut page = column![self.hero(t, pl, actions)].spacing(18);
        if let Some(note) = &self.featured_note {
            page = page.push(
                text(note.clone())
                    .size(ty::CALLOUT.size)
                    .font(body(500))
                    .color(col(t.accent_bright)),
            );
        }
        page.push(self.track_rows(t, &pl.songs, |i| Msg::PlayFeatured(pl.id.clone(), i), None))
            .width(Length::Fill)
            .into()
    }

    fn featured_by_id(&self, id: &str) -> Option<&RemotePlaylist> {
        self.featured.iter().find(|p| p.id == id)
    }

    fn load_featured(&self) -> Task<Msg> {
        let c = self.net.clone();
        Task::perform(async move { c.featured().await }, Msg::FeaturedLoaded)
    }

    /// "Add to playlist" overlay, opened by the + button on song cards.
    fn picker_layer(&self, t: Tokens) -> Element<'_, Msg> {
        let Some(song) = &self.picker else {
            return gap(Length::Shrink, Length::Shrink);
        };

        let mut list = Column::new().spacing(2);
        let mut n = 1usize;
        match &self.playlists {
            PlaylistsState::Ready(v) if !v.is_empty() => {
                n = v.len();
                for pl in v {
                    list = list.push(
                        button(
                            text(pl.name.clone())
                                .size(13)
                                .font(body(600))
                                .wrapping(Wrapping::None)
                                .color(col(t.label)),
                        )
                        .width(Length::Fill)
                        .padding(pad(10.0, 12.0, 10.0, 12.0))
                        .style(ghost(t))
                        .on_press(Msg::AddToPlaylist(pl.id.clone())),
                    );
                }
            }
            PlaylistsState::Ready(_) => {
                list = list.push(
                    text("No playlists yet. Create one on the Playlists page.")
                        .size(ty::CALLOUT.size)
                        .color(col(t.secondary_label)),
                );
            }
            _ => {
                list = list.push(
                    text("Loading playlists\u{2026}")
                        .size(ty::CALLOUT.size)
                        .color(col(t.secondary_label)),
                );
            }
        }

        let head = row![
            column![
                text("Add to playlist")
                    .size(16)
                    .font(display(800))
                    .color(col(t.label)),
                text(song.name.clone())
                    .size(11)
                    .font(body(400))
                    .wrapping(Wrapping::None)
                    .color(col(t.secondary_label)),
            ]
            .spacing(2),
            gap(Length::Fill, Length::Shrink),
            button(text("\u{00D7}").size(18).color(col(t.secondary_label)))
                .padding(pad(2.0, 8.0, 2.0, 8.0))
                .style(ghost(t))
                .on_press(Msg::ClosePicker),
        ]
        .align_y(Alignment::Center);

        let h = (n as f32 * 40.0).clamp(40.0, 240.0);
        let card = container(column![head, scrollable(list).height(Length::Fixed(h))].spacing(12))
            .width(320)
            .padding(16)
            .style(card_style(col(t.background), rgba(t.separator), 16.0));

        mouse_area(
            container(mouse_area(card).on_press(Msg::Noop))
                .center(Length::Fill)
                .style(fill_bg(Color::from_rgba(0.0, 0.0, 0.0, 0.55))),
        )
        .on_press(Msg::ClosePicker)
        .into()
    }

    // ---------- recently played ----------

    fn recent_page(&self, t: Tokens, main_w: f32, p: f32) -> Element<'_, Msg> {
        let cols = grid_cols(main_w);
        match &self.recent {
            RecentState::Loading => grid_skeleton(t, main_w, 2, p),
            RecentState::Failed(e) => retry_row(
                t,
                format!("Couldn't load your history: {e}"),
                Msg::ReloadAccount,
            ),
            RecentState::Ready(v) if v.is_empty() => empty_state(
                t,
                Icon::History,
                "Nothing played yet",
                "Songs you listen to show up here.",
            ),
            RecentState::Ready(v) => {
                let head = row![
                    text(format!(
                        "{} {}",
                        v.len(),
                        if v.len() == 1 { "song" } else { "songs" }
                    ))
                    .size(ty::CALLOUT.size)
                    .font(body(500))
                    .color(col(t.secondary_label)),
                    gap(Length::Fill, Length::Shrink),
                    outline_button(t, "Clear history", Some(Msg::ClearRecent)),
                ]
                .align_y(Alignment::Center)
                .width(Length::Fixed(cols as f32 * (TILE + GUT) - GUT));

                let mut grid = Column::new().spacing(22);
                for chunk in v.chunks(cols) {
                    let mut r = Row::new().spacing(GUT);
                    for s in chunk {
                        r = r.push(self.song_card(t, s));
                    }
                    grid = grid.push(r);
                }
                column![head, grid].spacing(18).into()
            }
        }
    }

    // ---------- settings / profile ----------

    fn settings_page(&self, t: Tokens, main_w: f32) -> Element<'_, Msg> {
        let w = (main_w - 56.0).clamp(240.0, 1100.0);
        let (name, username, email) = match &self.profile {
            Some(p) => (
                p.display_name.clone(),
                format!("@{}", p.username),
                p.email.clone(),
            ),
            None => ("Loading\u{2026}".to_string(), String::new(), String::new()),
        };
        let initial = name
            .chars()
            .next()
            .unwrap_or('H')
            .to_uppercase()
            .to_string();
        let avatar: Element<'_, Msg> = match self
            .profile
            .as_ref()
            .and_then(|p| p.avatar_url.as_ref())
            .and_then(|u| self.covers.get(u))
        {
            Some(Cover::Ready(h)) => image(h.clone())
                .width(72)
                .height(72)
                .border_radius(36.0)
                .into(),
            _ => container(
                text(initial)
                    .size(28)
                    .font(display(800))
                    .color(col(t.on_accent)),
            )
            .center(Length::Fixed(72.0))
            .style(fill_dot(col(t.accent), 36.0))
            .into(),
        };
        let ident = column![
            text(name).size(22).font(display(800)).color(col(t.label)),
            text(username)
                .size(ty::CALLOUT.size)
                .font(body(500))
                .color(col(t.accent_bright)),
            text(email)
                .size(ty::CALLOUT.size)
                .font(body(400))
                .color(col(t.secondary_label)),
        ]
        .spacing(3);
        let header = container(
            row![
                avatar,
                ident,
                gap(Length::Fill, Length::Shrink),
                outline_button(t, "Switch account", Some(Msg::ToggleAccounts)),
                outline_button(t, "Sign out", Some(Msg::SignOut)),
            ]
            .spacing(18)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding(20)
        .style(card_style(rgba(t.surface), rgba(t.separator), 16.0));

        let dark = matches!(self.mode, Mode::Dark);
        let appearance = panel(
            t,
            "Appearance",
            vec![
                pref(
                    t,
                    "Theme",
                    "Colours used across the app",
                    segmented(
                        t,
                        vec![
                            ("Dark", dark, Msg::SetDark(true)),
                            ("Light", !dark, Msg::SetDark(false)),
                        ],
                    ),
                ),
                pref(
                    t,
                    "Reduce motion",
                    "Calmer transitions and backgrounds",
                    switch(t, self.reduce_motion, Msg::ToggleReduceMotion),
                ),
            ],
        );
        let start =
            |label: &'static str, r: Route| (label, self.start_route == r, Msg::SetStart(r));
        let general = panel(
            t,
            "General",
            vec![pref(
                t,
                "Open on",
                "First page at launch",
                segmented(
                    t,
                    vec![
                        start("Home", Route::Home),
                        start("Library", Route::Library),
                        start("Playlists", Route::Playlists),
                    ],
                ),
            )],
        );
        let rep =
            |label: &'static str, r: Repeat, n: u8| (label, self.repeat == r, Msg::SetRepeat(n));
        let volume = slider(0.0..=100.0, self.volume, Msg::Volume)
            .on_release(Msg::VolumeRelease)
            .width(Length::Fixed(150.0))
            .style(accent_slider(t, 4.0));
        let playback = panel(
            t,
            "Playback",
            vec![
                pref(t, "Volume", "Remembered between launches", volume.into()),
                pref(
                    t,
                    "Shuffle",
                    "Play the queue in random order",
                    switch(t, self.shuffle, Msg::ToggleShuffle),
                ),
                pref(
                    t,
                    "Repeat",
                    "What happens at the end",
                    segmented(
                        t,
                        vec![
                            rep("Off", Repeat::Off, 0),
                            rep("All", Repeat::All, 1),
                            rep("One", Repeat::One, 2),
                        ],
                    ),
                ),
                pref(
                    t,
                    "Preload on hover",
                    "Faster starts, uses more data",
                    switch(t, self.preload, Msg::TogglePreload),
                ),
            ],
        );

        let preset =
            |label: &'static str, g: [f32; 5]| (label, self.eq == g, Msg::EqPreset(g));
        let mut bands = Column::new()
            .spacing(10)
            .padding(pad(14.0, 16.0, 14.0, 16.0))
            .push(
                text("Equalizer")
                    .size(ty::BODY.size)
                    .font(body(600))
                    .color(col(t.label)),
            )
            .push(segmented(
                t,
                vec![
                    preset("Flat", [0.0; 5]),
                    preset("Bass", [6.0, 3.0, 0.0, 0.0, 0.0]),
                    preset("Vocal", [-2.0, 0.0, 3.0, 3.0, 0.0]),
                    preset("Treble", [0.0, 0.0, 0.0, 3.0, 6.0]),
                ],
            ));
        for (i, (hz, gain)) in EQ_BANDS.iter().zip(self.eq).enumerate() {
            let label = if *hz >= 1000.0 {
                format!("{} kHz", hz / 1000.0)
            } else {
                format!("{hz} Hz")
            };
            bands = bands.push(
                row![
                    text(label)
                        .size(ty::CAPTION.size)
                        .width(Length::Fixed(64.0))
                        .color(col(t.secondary_label)),
                    slider(-12.0..=12.0, gain, move |v| Msg::EqBand(i, v))
                        .step(1.0)
                        .width(Length::Fill)
                        .style(accent_slider(t, 4.0)),
                    text(format!("{gain:+.0} dB"))
                        .size(ty::CAPTION.size)
                        .width(Length::Fixed(48.0))
                        .color(col(t.secondary_label)),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            );
        }
        let choice = |label: String, value: Option<String>| -> Element<'_, Msg> {
            let make = if self.device == value {
                accent_button
            } else {
                outline_button
            };
            make(t, &label, Some(Msg::SetDevice(value)))
        };
        let mut outputs = Column::new()
            .spacing(8)
            .padding(pad(14.0, 16.0, 14.0, 16.0))
            .push(
                text(if self.device_failed {
                    "Output device (couldn't open that one)"
                } else {
                    "Output device"
                })
                .size(ty::BODY.size)
                .font(body(600))
                .color(col(t.label)),
            )
            .push(choice("System default".to_string(), None));
        for name in &self.devices {
            outputs = outputs.push(choice(name.clone(), Some(name.clone())));
        }
        outputs = outputs.push(outline_button(t, "Refresh list", Some(Msg::RefreshDevices)));
        let audio = panel(
            t,
            "Audio",
            vec![
                pref(
                    t,
                    "Normalize volume",
                    "Evens out loud and quiet songs",
                    switch(t, self.normalize, Msg::ToggleNormalize),
                ),
                bands.into(),
                outputs.into(),
            ],
        );

        // Saved songs aren't necessarily on disk, so count the two separately.
        let (count, ready, missing, bytes) = match &self.library {
            LibState::Ready(v) => {
                let with = |s| v.iter().filter(|l| l.status == s).count();
                (
                    v.len(),
                    with(DownloadStatus::Ready),
                    with(DownloadStatus::Error),
                    v.iter().map(|l| l.bytes).sum::<u64>(),
                )
            }
            _ => (0, 0, 0, 0),
        };
        let summary = if self.clearing {
            "Removing\u{2026}".to_string()
        } else if self.clear_failed {
            "Some songs couldn't be removed".to_string()
        } else {
            match &self.library {
                LibState::Ready(_) => {
                    format!("{ready} of {count} saved songs downloaded, {}", fmt_bytes(bytes))
                }
                LibState::Loading => "Loading\u{2026}".to_string(),
                _ => "Couldn't load downloads".to_string(),
            }
        };
        let control: Element<'_, Msg> = if self.confirm_clear {
            row![
                outline_button(t, "Cancel", Some(Msg::ConfirmClearDownloads(false))),
                accent_button(t, "Yes, remove all", Some(Msg::ClearDownloads)),
            ]
            .spacing(8)
            .into()
        } else {
            outline_button(
                t,
                "Remove all",
                (count > 0 && !self.clearing).then_some(Msg::ConfirmClearDownloads(true)),
            )
        };
        let downloads = panel(
            t,
            "Downloads",
            {
                let mut rows = vec![pref(t, "Saved songs", &summary, control)];
                if missing > 0 && !self.clearing {
                    rows.push(pref(
                        t,
                        "Missing files",
                        "Saved, but not on the server's disk",
                        outline_button(t, "Download again", Some(Msg::DownloadMissing)),
                    ));
                }
                rows
            },
        );

        let storage = panel(
            t,
            "Storage",
            vec![pref(
                t,
                "Cached artwork",
                self.artwork_note.unwrap_or("Album covers saved on this computer"),
                outline_button(t, "Clear", Some(Msg::ClearArtwork)),
            )],
        );
        let key = |title: &str, keys: &str| {
            pref(
                t,
                title,
                "",
                text(keys.to_string())
                    .size(ty::CALLOUT.size)
                    .font(body(600))
                    .color(col(t.secondary_label))
                    .into(),
            )
        };
        let shortcuts = panel(
            t,
            "Keyboard shortcuts",
            vec![
                key("Play or pause", "Space"),
                key("Next or previous song", "Ctrl + Right / Left"),
                key("Search", "Ctrl + F"),
                key("Settings", "Ctrl + ,"),
                key("Light or dark theme", "Ctrl + T"),
                key("Back or forward", "Alt + Left / Right"),
                key("Close a popup", "Esc"),
            ],
        );

        let sections: Element<'_, Msg> = if main_w > 960.0 {
            row![
                column![playback, audio, downloads, storage].spacing(24).width(Length::Fill),
                column![appearance, general, shortcuts].spacing(24).width(Length::Fill),
            ]
            .spacing(24)
            .into()
        } else {
            column![playback, audio, appearance, general, downloads, storage, shortcuts]
                .spacing(24)
                .into()
        };

        let (dot, status) = match self.server_ok {
            Some(true) => (col(t.accent), "Server online"),
            Some(false) => (Color::from_rgb8(0xF8, 0x71, 0x71), "Server offline"),
            None => (col(t.tertiary_label), "Checking server"),
        };
        let footer = container(
            row![
                container(row![])
                    .width(7)
                    .height(7)
                    .style(fill_dot(dot, 3.5)),
                text(format!(
                    "{status}  \u{00B7}  {}  \u{00B7}  {APP_NAME} {}",
                    self.net.base(),
                    env!("CARGO_PKG_VERSION")
                ))
                .size(ty::CAPTION.size)
                .font(body(400))
                .color(col(t.tertiary_label)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .center_x(Length::Fill);

        column![header, sections, footer]
            .spacing(24)
            .width(Length::Fixed(w.min(1100.0)))
            .into()
    }

    // ---------- floating sidebar ----------

    fn sidebar(&self, t: Tokens) -> Element<'_, Msg> {
        let h = (self.win.height - SIDEBAR_TOP - SIDEBAR_BOTTOM).max(320.0);
        let current = self.history.current();

        let panel = shader(Layer {
            items: vec![Squircle::new(0.0, 0.0, SIDEBAR_W, h, 20.0)
                .fill(arr(t.panel.rgb, t.panel.a))
                .stroke(arr(t.separator.rgb, t.separator.a), 1.0)],
        })
        .width(SIDEBAR_W)
        .height(h);

        // App logo: white mark on dark, black mark on light.
        let mark = match self.mode {
            Mode::Dark => &self.logo_white,
            Mode::Light => &self.logo_black,
        };
        let logo = image(mark.clone()).width(LOGO_W).height(LOGO_H);
        let header = mouse_area(
            container(logo)
                .padding(pad(0.0, 0.0, 0.0, 22.0))
                .width(Length::Fill)
                .center_y(Length::Fixed(64.0)),
        )
        .on_press(Msg::Drag);

        let mut list = Column::new().spacing(2);
        for r in Route::NAV {
            list = list.push(sidebar_item(r, r == current, None, t));
        }

        let initial = self
            .display_name()
            .and_then(|n| n.chars().next())
            .unwrap_or('H')
            .to_uppercase()
            .to_string();
        let avatar: Element<'_, Msg> = match self
            .profile
            .as_ref()
            .and_then(|p| p.avatar_url.as_ref())
            .and_then(|u| self.covers.get(u))
        {
            Some(Cover::Ready(h)) => image(h.clone())
                .width(26)
                .height(26)
                .border_radius(13.0)
                .into(),
            _ => container(
                text(initial)
                    .size(11)
                    .font(display(800))
                    .color(col(t.on_accent)),
            )
            .center(Length::Fixed(26.0))
            .style(fill_dot(col(t.accent), 13.0))
            .into(),
        };
        let settings = sidebar_item(Route::Settings, current == Route::Settings, Some(avatar), t);

        let content = column![
            header,
            container(list).padding(pad(4.0, 10.0, 0.0, 10.0)),
            gap(Length::Fill, Length::Fill),
            container(self.now_card(t)).padding(pad(0.0, 10.0, 8.0, 10.0)),
            container(settings).padding(pad(8.0, 10.0, 10.0, 10.0)),
        ]
        .width(SIDEBAR_W)
        .height(h);

        container(stack![panel, content].width(SIDEBAR_W).height(h))
            .padding(pad(SIDEBAR_TOP, SIDEBAR_GAP, SIDEBAR_BOTTOM, SIDEBAR_LEFT))
            .into()
    }

    /// Mini "now playing" card at the bottom of the sidebar.
    fn now_card(&self, t: Tokens) -> Element<'_, Msg> {
        let art: Element<'_, Msg> = match self
            .current
            .as_ref()
            .and_then(|s| self.covers.get(&s.cover))
        {
            Some(Cover::Ready(h)) => image(h.clone())
                .width(TILE - 44.0)
                .height(TILE - 44.0)
                .border_radius(14.0)
                .into(),
            _ => container(icons::icon(Icon::Vinyl, 18.0, col(t.tertiary_label)))
                .center(Length::Fixed(44.0))
                .style(card_style(rgba(t.surface), rgba(t.separator), 22.0))
                .into(),
        };
        let (name, artist) = match &self.current {
            Some(s) => (s.name.clone(), s.artist.clone()),
            None => ("Nothing playing yet".to_string(), String::new()),
        };

        let mut c = column![art].spacing(10).align_x(Alignment::Center);
        c = c.push(
            container(
                text(name)
                    .size(ty::CAPTION.size)
                    .font(body(600))
                    .wrapping(Wrapping::None)
                    .color(if self.current.is_some() {
                        col(t.label)
                    } else {
                        col(t.tertiary_label)
                    }),
            )
            .width(Length::Fill)
            .clip(true)
            .center_x(Length::Fill),
        );
        if !artist.is_empty() {
            c = c.push(
                container(
                    text(artist)
                        .size(ty::CAPTION.size)
                        .font(body(400))
                        .wrapping(Wrapping::None)
                        .color(col(t.secondary_label)),
                )
                .width(Length::Fill)
                .clip(true)
                .center_x(Length::Fill),
            );
        }

        container(c)
            .width(Length::Fill)
            .padding(pad(16.0, 12.0, 14.0, 12.0))
            .style(card_style(rgba(t.surface), rgba(t.separator), 14.0))
            .into()
    }

    // ---------- toolbar ----------

    fn toolbar(&self, t: Tokens) -> Element<'_, Msg> {
        let can_back = self.history.can_back() || self.detail_open();
        let can_fwd = self.history.can_forward();
        let dim = |on: bool| {
            if on {
                col(t.label)
            } else {
                col(t.tertiary_label)
            }
        };

        let nav = row![
            icon_btn(
                Icon::CaretLeft,
                dim(can_back),
                18.0,
                can_back.then_some(Msg::Back),
                t
            ),
            icon_btn(
                Icon::CaretRight,
                dim(can_fwd),
                18.0,
                can_fwd.then_some(Msg::Forward),
                t
            ),
        ]
        .spacing(4);

        // Home and Search have their own large fields.
        let search: Element<'_, Msg> =
            if matches!(self.history.current(), Route::Home | Route::Search) {
                gap(Length::Shrink, Length::Shrink)
            } else {
                let mut field = row![
                    icon_btn(
                        Icon::Search,
                        col(t.secondary_label),
                        16.0,
                        Some(Msg::Go(Route::Search)),
                        t
                    ),
                    text_input("What do you want to play?  (Ctrl+F)", &self.query)
                        .on_input(Msg::SearchInput)
                        .on_submit(Msg::Go(Route::Search))
                        .size(14)
                        .font(body(500))
                        .padding(pad(10.0, 18.0, 10.0, 18.0))
                        .width(Length::Fixed(400.0))
                        .style(field_style(t)),
                ]
                .spacing(6)
                .align_y(Alignment::Center);
                if !self.query.is_empty() {
                    field = field.push(
                        button(text("\u{00D7}").size(18).color(col(t.secondary_label)))
                            .padding(pad(4.0, 10.0, 4.0, 10.0))
                            .style(ghost(t))
                            .on_press(Msg::SearchInput(String::new())),
                    );
                }
                field.into()
            };

        let controls = row![
            caption(rect_glyph(10.0, 1.0, false, t), Msg::Minimize, false, t),
            caption(
                rect_glyph(10.0, 10.0, true, t),
                Msg::ToggleMaximize,
                false,
                t
            ),
            caption(text("\u{00D7}").size(22).into(), Msg::Close, true, t),
        ];

        let bar = row![
            nav,
            gap(Length::Fill, Length::Shrink),
            search,
            gap(Length::Fill, Length::Shrink),
            controls,
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .padding(pad(0.0, 0.0, 0.0, 16.0))
        .height(TOOLBAR_H);

        mouse_area(bar)
            .on_press(Msg::Drag)
            .on_double_click(Msg::ToggleMaximize)
            .into()
    }

    // ---------- page host ----------

    fn page(&self, t: Tokens, main_w: f32) -> Element<'_, Msg> {
        let route = self.history.current();
        let p = self.slide.value.clamp(0.0, 1.0);
        let off = (1.0 - self.slide.value) * SLIDE_PX * self.dir;

        let dot = container(row![])
            .width(6)
            .height(6)
            .style(fill_dot(with_alpha(col(t.accent), p), 3.0));
        let eyebrow = row![
            dot,
            text(route.eyebrow())
                .size(ty::EYEBROW.size)
                .font(body(ty::EYEBROW.weight))
                .color(with_alpha(col(t.accent), p)),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let (heading, size) = if route == Route::Home {
            (
                match self.display_name() {
                    Some(n) => format!("Welcome back, {n}."),
                    None => "Welcome back.".to_string(),
                },
                40.0,
            )
        } else {
            (route.heading().to_string(), ty::LARGE_TITLE.size)
        };
        let title = text(heading)
            .size(size)
            .font(display(ty::LARGE_TITLE.weight))
            .color(with_alpha(col(t.label), p));
        let blurb = text(route.blurb())
            .size(ty::BODY.size)
            .font(body(400))
            .color(with_alpha(col(t.secondary_label), p));

        let mut content = Column::new().spacing(6);
        if route == Route::Home {
            content = content
                .push(eyebrow)
                .push(title)
                .push(blurb)
                .push(gap(Length::Shrink, Length::Fixed(14.0)));
        } else if !self.detail_open() {
            // Compact header; an open playlist has its own hero instead.
            let sub = if route == Route::Settings {
                text("Your account and preferences.")
                    .size(ty::BODY.size)
                    .font(body(400))
                    .color(with_alpha(col(t.secondary_label), p))
            } else {
                blurb
            };
            content = content
                .push(title.size(30))
                .push(sub)
                .push(gap(Length::Shrink, Length::Fixed(14.0)));
        }

        content = content.push(match route {
            Route::Home | Route::Search => self.home(t, main_w, p),
            Route::Library => self.library_page(t, main_w, p),
            Route::Playlists => self.playlists_page(t, main_w, p),
            Route::Recent => self.recent_page(t, main_w, p),
            Route::Settings => self.settings_page(t, main_w),
        });

        scrollable(container(content).padding(pad(
            TOOLBAR_H + 24.0,
            28.0 + (-off).max(0.0),
            PLAYER_H + PLAYER_BOTTOM + 40.0,
            28.0 + off.max(0.0),
        )))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    // ---------- Home ----------

    fn home(&self, t: Tokens, main_w: f32, p: f32) -> Element<'_, Msg> {
        let cols = grid_cols(main_w);
        let mut page = Column::new().spacing(22);

        page = page.push(self.search_bar(t, main_w));

        if self.server_ok == Some(false) {
            page = page.push(self.banner(t));
        }

        if !self.query.trim().is_empty() {
            page = page.push(self.results(t, main_w, cols, p));
        } else {
            page = page.push(self.chips(t));
            for shelf in &self.shelves {
                page = page.push(self.shelf_view(t, shelf, cols, main_w, p));
            }
        }
        page.into()
    }

    fn search_bar(&self, t: Tokens, main_w: f32) -> Element<'_, Msg> {
        let input = text_input("Search songs, artists, albums\u{2026}", &self.query)
            .on_input(Msg::SearchInput)
            .size(14)
            .font(body(500))
            .padding(pad(11.0, 18.0, 11.0, 18.0))
            .width(Length::Fixed((main_w - 56.0 - 80.0).clamp(240.0, 520.0)))
            .style(
                move |_: &Theme, status: text_input::Status| text_input::Style {
                    background: Background::Color(rgba(t.surface)),
                    border: Border {
                        color: if matches!(status, text_input::Status::Focused { .. }) {
                            with_alpha(col(t.accent), 0.55)
                        } else {
                            rgba(t.separator)
                        },
                        width: 1.0,
                        radius: 9999.0.into(),
                    },
                    icon: col(t.tertiary_label),
                    placeholder: col(t.tertiary_label),
                    value: col(t.label),
                    selection: with_alpha(col(t.accent), 0.35),
                },
            );

        let mut r = Row::new().spacing(8).align_y(Alignment::Center).push(input);
        if !self.query.is_empty() {
            r = r.push(
                button(
                    text("Clear")
                        .size(ty::CALLOUT.size)
                        .font(body(600))
                        .color(col(t.secondary_label)),
                )
                .padding(pad(7.0, 12.0, 7.0, 12.0))
                .style(ghost(t))
                .on_press(Msg::ClearSearch),
            );
        }
        r.into()
    }

    fn banner(&self, t: Tokens) -> Element<'_, Msg> {
        let msg = format!(
            "Can't reach lb-server at {}. Start it with: cargo run --release -p lb-server",
            self.net.base()
        );
        container(
            row![
                text(msg)
                    .size(ty::CALLOUT.size)
                    .font(body(500))
                    .color(Color::from_rgb8(0xFC, 0xA5, 0xA5)),
                gap(Length::Fill, Length::Shrink),
                button(
                    text("Retry")
                        .size(ty::CALLOUT.size)
                        .font(body(600))
                        .color(col(t.label))
                )
                .padding(pad(6.0, 12.0, 6.0, 12.0))
                .style(ghost(t))
                .on_press(Msg::Retry),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        )
        .padding(pad(10.0, 14.0, 10.0, 14.0))
        .style(card_style(
            Color::from_rgba8(255, 68, 102, 0.10),
            Color::from_rgba8(255, 68, 102, 0.25),
            12.0,
        ))
        .into()
    }

    fn results(&self, t: Tokens, main_w: f32, cols: usize, p: f32) -> Element<'_, Msg> {
        match &self.search {
            SearchState::Idle => gap(Length::Shrink, Length::Shrink),
            SearchState::Loading => grid_skeleton(t, main_w, 2, p),
            SearchState::Failed(e) => text(format!("Search failed: {e}"))
                .size(ty::BODY.size)
                .color(col(t.secondary_label))
                .into(),
            SearchState::Ready(songs) if songs.is_empty() => text(format!(
                "No results for \u{201C}{}\u{201D}",
                self.query.trim()
            ))
            .size(ty::BODY.size)
            .color(col(t.secondary_label))
            .into(),
            SearchState::Ready(songs) => {
                let mut c = Column::new().spacing(22);
                for chunk in songs.chunks(cols) {
                    let mut r = Row::new().spacing(GUT);
                    for s in chunk {
                        r = r.push(self.song_card(t, s));
                    }
                    c = c.push(r);
                }
                c.into()
            }
        }
    }

    fn chips(&self, t: Tokens) -> Element<'_, Msg> {
        let mut r = Row::new().spacing(8);
        for (i, g) in GENRES.iter().enumerate() {
            let on = i == self.genre;
            let fg = if on {
                t.accent_bright
            } else {
                t.secondary_label
            };
            r = r.push(
                button(
                    text(*g)
                        .size(ty::CALLOUT.size)
                        .font(body(600))
                        .color(col(fg)),
                )
                .padding(pad(7.0, 16.0, 7.0, 16.0))
                .style(move |_: &Theme, status: button::Status| {
                    let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
                    let bg = if on {
                        rgba(t.selection)
                    } else if hot {
                        rgba(t.fill)
                    } else {
                        rgba(t.surface)
                    };
                    button::Style {
                        background: Some(Background::Color(bg)),
                        text_color: col(fg),
                        border: Border {
                            color: if on {
                                with_alpha(col(t.accent), 0.4)
                            } else {
                                rgba(t.separator)
                            },
                            width: 1.0,
                            radius: 9999.0.into(),
                        },
                        ..button::Style::default()
                    }
                })
                .on_press(Msg::Genre(i)),
            );
        }
        r.into()
    }

    fn shelf_view(
        &self,
        t: Tokens,
        shelf: &Shelf,
        cols: usize,
        main_w: f32,
        p: f32,
    ) -> Element<'_, Msg> {
        let mut head = Row::new().spacing(10).align_y(Alignment::Center).push(
            container(row![])
                .width(7)
                .height(7)
                .style(fill_dot(col(t.accent), 3.5)),
        );
        head = head.push(
            text(shelf.plan.title)
                .size(18)
                .font(display(800))
                .color(col(t.label)),
        );
        if let Some(b) = shelf.plan.badge {
            let c = match b {
                "HOT" => Color::from_rgb8(0xFF, 0x6B, 0x00),
                "NEW" => Color::from_rgb8(0xFF, 0x4B, 0x4B),
                _ => col(t.accent),
            };
            head = head.push(
                container(text(b).size(9).font(body(600)).color(Color::WHITE))
                    .padding(pad(2.0, 7.0, 2.0, 7.0))
                    .style(fill_dot(c, 6.0)),
            );
        }

        let body_el: Element<'_, Msg> = match &shelf.state {
            ShelfState::Loading => grid_skeleton(t, main_w, 1, p),
            ShelfState::Failed(e) => row![
                text(format!("Couldn't load this shelf: {e}"))
                    .size(ty::CALLOUT.size)
                    .color(col(t.secondary_label)),
                button(
                    text("Retry")
                        .size(ty::CALLOUT.size)
                        .font(body(600))
                        .color(col(t.label))
                )
                .padding(pad(6.0, 12.0, 6.0, 12.0))
                .style(ghost(t))
                .on_press(Msg::Retry),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .into(),
            ShelfState::Ready(songs) if songs.is_empty() => text("No tracks found")
                .size(ty::CALLOUT.size)
                .color(col(t.secondary_label))
                .into(),
            // One row: as many cards as fit the window.
            ShelfState::Ready(songs) => {
                let mut r = Row::new().spacing(GUT);
                for s in songs.iter().take(cols) {
                    r = r.push(self.song_card(t, s));
                }
                r.into()
            }
        };

        column![head, body_el].spacing(14).into()
    }

    /// Home / search card: click plays, the corner button saves it to the library.
    fn song_card(&self, t: Tokens, song: &Song) -> Element<'_, Msg> {
        let saved = matches!(
            &self.library,
            LibState::Ready(v) if v.iter().any(|l| l.song.youtube_id == song.youtube_id)
        );
        let dl = button(
            container(icons::icon(
                Icon::Download,
                14.0,
                if saved {
                    col(t.accent_bright)
                } else {
                    col(t.secondary_label)
                },
            ))
            .center(Length::Fill),
        )
        .width(28)
        .height(28)
        .padding(0)
        .style(ghost(t))
        .on_press(Msg::Download(song.clone()));
        let add = button(
            container(
                text("+")
                    .size(18)
                    .font(body(600))
                    .color(col(t.secondary_label)),
            )
            .center(Length::Fill),
        )
        .width(28)
        .height(28)
        .padding(0)
        .style(ghost(t))
        .on_press(Msg::OpenPicker(song.clone()));
        self.card(t, song, DownloadStatus::Ready, row![add, dl].into())
    }

    /// Shared card: cover, title, artist and a trailing action button.
    fn card<'a>(
        &'a self,
        t: Tokens,
        song: &Song,
        state: DownloadStatus,
        action: Element<'a, Msg>,
    ) -> Element<'a, Msg> {
        let ready = state == DownloadStatus::Ready;
        let active = self.current.as_ref().is_some_and(|c| c.id == song.id);

        let cover: Element<'a, Msg> = match self.covers.get(&song.cover) {
            Some(Cover::Ready(h)) => image(h.clone())
                .width(TILE)
                .height(TILE)
                .border_radius(18.0)
                .into(),
            // Loading / failed: a quiet placeholder tile.
            _ => container(row![])
                .width(TILE)
                .height(TILE)
                .style(card_style(rgba(t.fill), Color::TRANSPARENT, 18.0))
                .into(),
        };
        let art: Element<'a, Msg> = if ready {
            cover
        } else {
            let (label, color) = if state == DownloadStatus::Downloading {
                ("Downloading\u{2026}", col(t.label))
            } else {
                ("Download failed", Color::from_rgb8(0xFC, 0xA5, 0xA5))
            };
            let veil = container(
                text(label)
                    .size(ty::CALLOUT.size)
                    .font(body(600))
                    .color(color),
            )
            .center(Length::Fixed(TILE))
            .style(fill_dot(Color::from_rgba(0.0, 0.0, 0.0, 0.55), 18.0));
            stack![cover, veil].width(TILE).height(TILE).into()
        };

        let name_color = if active {
            col(t.accent_bright)
        } else {
            col(t.label)
        };
        let meta = container(
            column![
                text(song.name.clone())
                    .size(13)
                    .font(display(700))
                    .wrapping(Wrapping::None)
                    .color(name_color),
                text(song.artist.clone())
                    .size(ty::CAPTION.size)
                    .font(body(400))
                    .wrapping(Wrapping::None)
                    .color(col(t.secondary_label)),
            ]
            .spacing(3),
        )
        .width(Length::Fill)
        .clip(true)
        .padding(pad(10.0, 2.0, 0.0, 2.0));

        let plain = |_: &Theme, _: button::Status| button::Style::default();
        let mut art_btn = button(art).padding(0).style(plain);
        let mut meta_btn = button(meta).padding(0).width(Length::Fill).style(plain);
        if ready {
            art_btn = art_btn.on_press(Msg::Play(song.clone()));
            meta_btn = meta_btn.on_press(Msg::Play(song.clone()));
        }

        let foot = row![meta_btn, container(action).padding(pad(6.0, 0.0, 0.0, 0.0))]
            .width(TILE)
            .align_y(Alignment::Start);

        mouse_area(column![art_btn, foot])
            .on_enter(Msg::Hover(song.youtube_id.clone()))
            .into()
    }

    // ---------- library ----------

    fn load_library(&self) -> Task<Msg> {
        let c = self.net.clone();
        Task::perform(async move { c.library().await }, Msg::LibraryLoaded)
    }

    /// Refresh data when a page opens.
    fn on_enter(&self) -> Task<Msg> {
        if !self.signed_in {
            return Task::none();
        }
        match self.history.current() {
            Route::Library | Route::Settings => self.load_library(),
            Route::Playlists => Task::batch([self.load_playlists(), self.load_featured()]),
            Route::Recent => self.load_recent(),
            _ => Task::none(),
        }
    }

    fn ready_library_songs(&self) -> Vec<Song> {
        match &self.library {
            LibState::Ready(v) => v
                .iter()
                .filter(|l| l.status == DownloadStatus::Ready)
                .map(|l| l.song.clone())
                .collect(),
            _ => Vec::new(),
        }
    }

    fn library_page(&self, t: Tokens, main_w: f32, p: f32) -> Element<'_, Msg> {
        let cols = grid_cols(main_w);
        match &self.library {
            LibState::Loading => grid_skeleton(t, main_w, 2, p),
            LibState::Failed(e) => row![
                text(format!("Couldn't load your library: {e}"))
                    .size(ty::CALLOUT.size)
                    .color(col(t.secondary_label)),
                button(
                    text("Retry")
                        .size(ty::CALLOUT.size)
                        .font(body(600))
                        .color(col(t.label))
                )
                .padding(pad(6.0, 12.0, 6.0, 12.0))
                .style(ghost(t))
                .on_press(Msg::Retry),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .into(),
            LibState::Ready(songs) if songs.is_empty() => container(
                column![
                    icons::icon(Icon::Vinyl, 40.0, col(t.tertiary_label)),
                    text("Nothing saved yet")
                        .size(18)
                        .font(display(800))
                        .color(col(t.label)),
                    text("Tap the download button under any song to keep it here.")
                        .size(ty::CALLOUT.size)
                        .font(body(400))
                        .color(col(t.secondary_label)),
                ]
                .spacing(10)
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .padding(pad(48.0, 0.0, 0.0, 0.0))
            .center_x(Length::Fill)
            .into(),
            LibState::Ready(songs) => {
                let total: u64 = songs.iter().map(|l| l.bytes).sum();
                let summary = format!(
                    "{} {} \u{00B7} {}",
                    songs.len(),
                    if songs.len() == 1 { "song" } else { "songs" },
                    fmt_bytes(total)
                );
                let play_all = button(
                    row![
                        icons::icon(Icon::PlayFill, 14.0, Color::BLACK),
                        text("Play all")
                            .size(ty::CALLOUT.size)
                            .font(body(600))
                            .color(Color::BLACK),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding(pad(8.0, 16.0, 8.0, 14.0))
                .style(move |_: &Theme, status: button::Status| {
                    let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
                    button::Style {
                        background: Some(Background::Color(if hot {
                            col(t.accent_bright)
                        } else {
                            col(t.accent)
                        })),
                        text_color: Color::BLACK,
                        border: Border {
                            radius: 9999.0.into(),
                            ..Border::default()
                        },
                        ..button::Style::default()
                    }
                })
                .on_press(Msg::PlayLibrary);

                let head = row![
                    text(summary)
                        .size(ty::CALLOUT.size)
                        .font(body(500))
                        .color(col(t.secondary_label)),
                    gap(Length::Fill, Length::Shrink),
                    play_all,
                ]
                .align_y(Alignment::Center)
                .width(Length::Fixed(cols as f32 * (TILE + GUT) - GUT));

                let mut grid = Column::new().spacing(22);
                for chunk in songs.chunks(cols) {
                    let mut r = Row::new().spacing(GUT);
                    for item in chunk {
                        let del = button(
                            container(icons::icon(Icon::Trash, 14.0, col(t.tertiary_label)))
                                .center(Length::Fill),
                        )
                        .width(28)
                        .height(28)
                        .padding(0)
                        .style(ghost(t))
                        .on_press(Msg::DeleteSong(item.song.youtube_id.clone()));
                        r = r.push(self.card(t, &item.song, item.status, del.into()));
                    }
                    grid = grid.push(r);
                }
                column![head, grid].spacing(18).into()
            }
        }
    }

    // ---------- queue panel ----------

    fn queue_panel(&self, t: Tokens) -> Element<'_, Msg> {
        if !self.show_queue {
            return gap(Length::Shrink, Length::Shrink);
        }
        container(self.queue_card(t, 320.0, Length::Fixed(400.0)))
            .padding(pad(0.0, 24.0, PLAYER_H + PLAYER_BOTTOM + 12.0, 0.0))
            .align_right(Length::Fill)
            .align_bottom(Length::Fill)
            .into()
    }

    /// The queue list card, shared by the mini queue panel and the Now Playing view.
    fn queue_card(&self, t: Tokens, w: f32, h: Length) -> Element<'_, Msg> {
        let cur = self.queue.position();
        let mut list = Column::new().spacing(2);
        for (i, s) in self.queue.in_order().into_iter().enumerate() {
            let fg = if Some(i) == cur {
                col(t.accent_bright)
            } else {
                col(t.label)
            };
            let label = container(
                column![
                    text(s.name.clone())
                        .size(13)
                        .font(body(600))
                        .wrapping(Wrapping::None)
                        .color(fg),
                    text(s.artist.clone())
                        .size(11)
                        .font(body(400))
                        .wrapping(Wrapping::None)
                        .color(col(t.secondary_label)),
                ]
                .spacing(2),
            )
            .width(Length::Fill)
            .clip(true);
            list = list.push(
                button(label)
                    .width(Length::Fill)
                    .padding(pad(8.0, 10.0, 8.0, 10.0))
                    .style(ghost(t))
                    .on_press(Msg::JumpTo(i)),
            );
        }

        let body_el: Element<'_, Msg> = if self.queue.is_empty() {
            text("Queue is empty. Play a song to start one.")
                .size(ty::CALLOUT.size)
                .color(col(t.secondary_label))
                .into()
        } else {
            scrollable(list).height(Length::Fill).into()
        };

        let head = row![
            text("Queue")
                .size(16)
                .font(display(800))
                .color(col(t.label)),
            gap(Length::Fill, Length::Shrink),
            button(text("\u{00D7}").size(18).color(col(t.secondary_label)))
                .padding(pad(2.0, 8.0, 2.0, 8.0))
                .style(ghost(t))
                .on_press(Msg::ToggleQueue),
        ]
        .align_y(Alignment::Center);

        container(column![head, body_el].spacing(10))
            .width(w)
            .height(h)
            .padding(14)
            .style(card_style(col(t.background), rgba(t.separator), 16.0))
            .into()
    }

    // ---------- full-screen Now Playing ----------

    fn now_playing(&self, t: Tokens) -> Element<'_, Msg> {
        let acc = self.lava.accent();
        let on = |b: bool| {
            if b {
                acc
            } else {
                col(t.secondary_label)
            }
        };

        // top bar: back, title, queue toggle, window controls
        let top = mouse_area(
            row![
                icon_btn(Icon::CaretDown, col(t.label), 18.0, Some(Msg::Collapse), t),
                gap(Length::Fill, Length::Shrink),
                text("NOW PLAYING")
                    .size(ty::EYEBROW.size)
                    .font(body(ty::EYEBROW.weight))
                    .color(col(t.secondary_label)),
                gap(Length::Fill, Length::Shrink),
                icon_btn(
                    Icon::Queue,
                    on(self.show_queue),
                    16.0,
                    Some(Msg::ToggleQueue),
                    t
                ),
                gap(Length::Fixed(8.0), Length::Shrink),
                row![
                    caption(rect_glyph(10.0, 1.0, false, t), Msg::Minimize, false, t),
                    caption(
                        rect_glyph(10.0, 10.0, true, t),
                        Msg::ToggleMaximize,
                        false,
                        t
                    ),
                    caption(text("\u{00D7}").size(22).into(), Msg::Close, true, t),
                ],
            ]
            .spacing(4)
            .align_y(Alignment::Center)
            .padding(pad(0.0, 0.0, 0.0, 16.0))
            .height(TOOLBAR_H),
        )
        .on_press(Msg::Drag)
        .on_double_click(Msg::ToggleMaximize);

        // left: big cover + title + artist
        let art: Element<'_, Msg> = match self
            .current
            .as_ref()
            .and_then(|s| self.covers.get(&s.cover))
        {
            Some(Cover::Ready(h)) => image(h.clone())
                .width(340)
                .height(340)
                .border_radius(20.0)
                .into(),
            _ => container(icons::icon(Icon::Vinyl, 48.0, col(t.tertiary_label)))
                .center(Length::Fixed(340.0))
                .style(card_style(rgba(t.surface), rgba(t.separator), 20.0))
                .into(),
        };
        let (name, artist) = match &self.current {
            Some(s) => (s.name.clone(), s.artist.clone()),
            None => ("Not playing".to_string(), APP_NAME.to_string()),
        };
        let (name, artist) = split_title(&name, &artist);
        let left = column![
            art,
            container(text(name).size(24).font(display(800)).color(col(t.label)),).width(340),
            text(artist)
                .size(14)
                .font(body(400))
                .wrapping(Wrapping::None)
                .color(col(t.secondary_label)),
        ]
        .spacing(10);

        // middle: lyrics and optional queue card
        let mut mid = Row::new()
            .spacing(32)
            .align_y(Alignment::Center)
            .push(container(left).center_y(Length::Fill))
            .push(
                container(self.lyrics_view(t, acc))
                    .width(Length::Fill)
                    .height(Length::Fill),
            );
        if self.show_queue {
            mid = mid.push(self.queue_card(t, 340.0, Length::Fill));
        }
        let mid = container(mid)
            .padding(pad(8.0, 56.0, 8.0, 56.0))
            .width(Length::Fill)
            .height(Length::Fill);

        // bottom: volume + counter, seek bar, transport
        let (pos, dur) = self
            .player
            .as_ref()
            .map_or((0.0, 0.0), |p| (p.position_secs(), p.duration_secs()));
        let frac = if dur > 0.0 {
            (pos / dur).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let shown = self.seek_drag.unwrap_or(frac);
        let count = format!(
            "{} / {}",
            self.queue.position().map_or(0, |p| p + 1),
            self.queue.in_order().len()
        );

        let vol_row = row![
            self.volume_button(t, 18.0),
            gap(Length::Fill, Length::Shrink),
            text(count)
                .size(ty::CAPTION.size)
                .font(body(500))
                .color(col(t.tertiary_label)),
        ]
        .spacing(10)
        .width(Length::Fill)
        .align_y(Alignment::Center);

        let seek = row![
            text(fmt_time(pos))
                .size(11)
                .font(body(500))
                .color(col(t.tertiary_label)),
            slider(0.0..=1.0, shown, Msg::SeekChange)
                .step(0.001_f32)
                .on_release(Msg::SeekRelease)
                .style(move |_: &Theme, _status: iced::widget::slider::Status| {
                    iced::widget::slider::Style {
                        rail: iced::widget::slider::Rail {
                            backgrounds: (
                                Background::Color(acc),
                                Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.18)),
                            ),
                            width: 4.0,
                            border: Border {
                                radius: 2.0.into(),
                                ..Border::default()
                            },
                        },
                        handle: iced::widget::slider::Handle {
                            shape: iced::widget::slider::HandleShape::Circle { radius: 6.0 },
                            background: Background::Color(Color::WHITE),
                            border_width: 0.0,
                            border_color: Color::TRANSPARENT,
                        },
                    }
                }),
            text(fmt_time(dur))
                .size(11)
                .font(body(500))
                .color(col(t.tertiary_label)),
        ]
        .spacing(12)
        .width(Length::Fill)
        .align_y(Alignment::Center);

        let play = button(
            container(icons::icon(
                if self.playing {
                    Icon::PauseFill
                } else {
                    Icon::PlayFill
                },
                26.0,
                Color::BLACK,
            ))
            .center(Length::Fill),
        )
        .width(60)
        .height(60)
        .padding(0)
        .style(move |_: &Theme, status: button::Status| {
            let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(if hot { acc } else { Color::WHITE })),
                text_color: Color::BLACK,
                border: Border {
                    radius: 30.0.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            }
        })
        .on_press(Msg::TogglePlay);

        let mut transport = row![
            icon_btn(
                Icon::Shuffle,
                on(self.shuffle),
                18.0,
                Some(Msg::ToggleShuffle),
                t
            ),
            icon_btn(Icon::SkipBack, col(t.label), 22.0, Some(Msg::Prev), t),
            play,
            icon_btn(Icon::SkipForward, col(t.label), 22.0, Some(Msg::Next), t),
            icon_btn(
                Icon::Repeat,
                on(self.repeat != Repeat::Off),
                18.0,
                Some(Msg::ToggleRepeat),
                t
            ),
        ]
        .spacing(20)
        .align_y(Alignment::Center);
        if self.repeat == Repeat::One {
            transport = transport.push(text("1").size(12).font(body(600)).color(acc));
        }

        let bottom = container(
            column![vol_row, seek, container(transport).center_x(Length::Fill)]
                .spacing(14)
                .width(Length::Fill),
        )
        .padding(pad(8.0, 56.0, 28.0, 56.0))
        .width(Length::Fill);

        let page = column![top, mid, bottom]
            .width(Length::Fill)
            .height(Length::Fill);

        let lava_bg = iced::widget::canvas(lava::Lava {
            colors: self.lava.blended(),
            phase: self.lava.phase,
        })
        .width(Length::Fill)
        .height(Length::Fill);

        stack![
            container(row![])
                .width(Length::Fill)
                .height(Length::Fill)
                .style(fill_bg(col(t.background))),
            lava_bg,
            container(row![])
                .width(Length::Fill)
                .height(Length::Fill)
                .style(fill_bg(with_alpha(col(t.background), 0.55))),
            page,
            self.volume_np_layer(t),
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    // ---------- volume popover ----------

    /// Speaker button: click cycles half -> mute -> full, hover opens the popover.
    fn volume_button(&self, t: Tokens, size: f32) -> Element<'_, Msg> {
        let color = if self.show_volume {
            col(t.accent_bright)
        } else if self.volume <= 0.5 {
            col(t.tertiary_label)
        } else {
            col(t.secondary_label)
        };
        mouse_area(icon_btn(
            vol_icon(self.volume),
            color,
            size,
            Some(Msg::CycleVolume),
            t,
        ))
        .on_enter(Msg::VolumeEnter)
        .on_exit(Msg::VolumeLeave)
        .into()
    }

    /// The floating card: big readout, accent slider, scale labels.
    fn volume_card(&self, t: Tokens) -> Element<'_, Msg> {
        let v = self.volume.round() as u32;
        let head = row![
            text(format!("{v}"))
                .size(28)
                .font(display(800))
                .color(col(t.label)),
            text("%")
                .size(ty::CALLOUT.size)
                .font(body(600))
                .color(col(t.tertiary_label)),
            gap(Length::Fill, Length::Shrink),
            icons::icon(vol_icon(self.volume), 18.0, col(t.accent_bright)),
        ]
        .spacing(4)
        .align_y(Alignment::Center);

        let bar = slider(0.0..=100.0, self.volume, Msg::Volume)
            .step(1.0_f32)
            .on_release(Msg::VolumeRelease)
            .height(20.0)
            .style(accent_slider(t, 6.0));

        let scale = row![
            text("0")
                .size(10)
                .font(body(500))
                .color(col(t.tertiary_label)),
            gap(Length::Fill, Length::Shrink),
            text("100")
                .size(10)
                .font(body(500))
                .color(col(t.tertiary_label)),
        ];

        let card = container(column![head, bar, scale].spacing(10))
            .width(220)
            .padding(pad(14.0, 16.0, 12.0, 16.0))
            .style(move |_: &Theme| container::Style {
                background: Some(Background::Color(mix(
                    col(t.background),
                    col(t.label),
                    0.07,
                ))),
                border: Border {
                    color: with_alpha(col(t.accent), 0.30),
                    width: 1.0,
                    radius: 18.0.into(),
                },
                shadow: iced::Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, 0.5),
                    offset: iced::Vector::new(0.0, 10.0),
                    blur_radius: 30.0,
                },
                ..container::Style::default()
            });

        mouse_area(card)
            .on_enter(Msg::VolumeEnter)
            .on_exit(Msg::VolumeLeave)
            .into()
    }

    /// Popover above the speaker button in the floating player pill.
    fn volume_layer(&self, t: Tokens, main_w: f32) -> Element<'_, Msg> {
        if !self.show_volume || self.expanded {
            return gap(Length::Shrink, Length::Shrink);
        }
        let w = (main_w - 48.0).clamp(360.0, PLAYER_MAX_W);
        // Pill edge + (right padding 16 + 3 buttons/gaps to the right of the speaker) - half the card.
        let right = (main_w - w) / 2.0 + 43.0;
        container(self.volume_card(t))
            .padding(pad(0.0, right, PLAYER_H + PLAYER_BOTTOM + 8.0, 0.0))
            .align_right(Length::Fill)
            .align_bottom(Length::Fill)
            .into()
    }

    /// Popover above the speaker button in the full-screen Now Playing view.
    fn volume_np_layer(&self, t: Tokens) -> Element<'_, Msg> {
        if !self.show_volume {
            return gap(Length::Shrink, Length::Shrink);
        }
        container(self.volume_card(t))
            .padding(pad(0.0, 0.0, NP_VOLUME_BOTTOM, 56.0))
            .align_left(Length::Fill)
            .align_bottom(Length::Fill)
            .into()
    }

    fn lyrics_view(&self, t: Tokens, accent: Color) -> Element<'_, Msg> {
        let Some(song) = &self.current else {
            return lyrics_note(t, "Nothing playing".into());
        };
        let lyrics = match self.lyrics.get(&song.id) {
            None | Some(LyricsState::Loading) => {
                return lyrics_note(t, "Loading lyrics\u{2026}".into())
            }
            Some(LyricsState::Missing) => return lyrics_note(t, "No lyrics found".into()),
            Some(LyricsState::Failed(e)) => {
                return lyrics_note(t, format!("Couldn't load lyrics: {e}"))
            }
            Some(LyricsState::Ready(l)) => l,
        };
        if lyrics.instrumental {
            return lyrics_note(t, "Instrumental".into());
        }

        if lyrics.synced {
            let pos = self.player.as_ref().map_or(0.0, |p| p.position_secs());
            let cur = lyrics.current_index(pos);
            let center = cur.unwrap_or(0) as i64;
            let mut c = Column::new().spacing(14).width(Length::Fill);
            for i in (center - 3)..=(center + 4) {
                let Some(line) = usize::try_from(i).ok().and_then(|i| lyrics.lines.get(i)) else {
                    continue;
                };
                let is_cur = cur == Some(i as usize);
                let (size, alpha) = if is_cur {
                    (28.0, 1.0)
                } else {
                    (
                        20.0,
                        match (i - center).unsigned_abs() {
                            0 | 1 => 0.5,
                            2 => 0.32,
                            _ => 0.2,
                        },
                    )
                };
                let label = if line.text.is_empty() {
                    "\u{266A}".to_string()
                } else {
                    line.text.clone()
                };
                c = c.push(
                    text(label)
                        .size(size)
                        .font(if is_cur { display(800) } else { body(600) })
                        .color(if is_cur {
                            accent
                        } else {
                            with_alpha(col(t.label), alpha)
                        }),
                );
            }
            return container(c)
                .width(Length::Fill)
                .height(Length::Fill)
                .center_y(Length::Fill)
                .into();
        }

        let mut c = Column::new().spacing(8).width(Length::Fill);
        for l in &lyrics.lines {
            c = c.push(
                text(l.text.clone())
                    .size(16)
                    .font(body(600))
                    .color(col(t.secondary_label)),
            );
        }
        scrollable(c).height(Length::Fill).into()
    }

    // ---------- floating player bar ----------

    fn player_layer(&self, t: Tokens, main_w: f32) -> Element<'_, Msg> {
        let w = (main_w - 48.0).clamp(360.0, PLAYER_MAX_W);
        container(self.player(t, w))
            .padding(pad(0.0, 0.0, PLAYER_BOTTOM, 0.0))
            .center_x(Length::Fill)
            .align_bottom(Length::Fill)
            .into()
    }

    fn player(&self, t: Tokens, w: f32) -> Element<'_, Msg> {
        let glass = shader(Glass::new(Material::Thick, self.mode, 20.0))
            .width(w)
            .height(PLAYER_H);

        let on = |b: bool| {
            if b {
                col(t.accent_bright)
            } else {
                col(t.secondary_label)
            }
        };
        let off = col(t.tertiary_label);

        // left: artwork + meta
        let art: Element<'_, Msg> = match self
            .current
            .as_ref()
            .and_then(|s| self.covers.get(&s.cover))
        {
            Some(Cover::Ready(h)) => image(h.clone())
                .width(44)
                .height(44)
                .border_radius(10.0)
                .into(),
            _ => shader(Layer {
                items: vec![
                    Squircle::new(0.0, 0.0, 44.0, 44.0, 10.0).fill(arr(t.selection.rgb, 0.5))
                ],
            })
            .width(44)
            .height(44)
            .into(),
        };
        let (name, artist) = match &self.current {
            Some(s) => (s.name.clone(), s.artist.clone()),
            None => ("Not playing".to_string(), APP_NAME.to_string()),
        };
        let meta = container(
            column![
                text(name)
                    .size(ty::BODY.size)
                    .font(body(600))
                    .wrapping(Wrapping::None)
                    .color(col(t.label)),
                text(artist)
                    .size(ty::CAPTION.size)
                    .font(body(400))
                    .wrapping(Wrapping::None)
                    .color(col(t.secondary_label)),
            ]
            .spacing(2),
        )
        .width(Length::Fill)
        .clip(true);
        let left = container(row![art, meta].spacing(12).align_y(Alignment::Center))
            .width(Length::FillPortion(3));

        // centre: transport (big white play button, green on hover)
        let play = button(
            container(icons::icon(
                if self.playing {
                    Icon::PauseFill
                } else {
                    Icon::PlayFill
                },
                20.0,
                Color::BLACK,
            ))
            .center(Length::Fill),
        )
        .width(44)
        .height(44)
        .padding(0)
        .style(move |_: &Theme, status: button::Status| {
            let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(if hot {
                    col(t.accent_bright)
                } else {
                    Color::WHITE
                })),
                text_color: Color::BLACK,
                border: Border {
                    radius: 22.0.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            }
        })
        .on_press(Msg::TogglePlay);

        let repeat_on = self.repeat != Repeat::Off;
        let mut centre = row![
            icon_btn(
                Icon::Shuffle,
                on(self.shuffle),
                16.0,
                Some(Msg::ToggleShuffle),
                t
            ),
            icon_btn(Icon::SkipBack, col(t.label), 18.0, Some(Msg::Prev), t),
            play,
            icon_btn(Icon::SkipForward, col(t.label), 18.0, Some(Msg::Next), t),
            icon_btn(
                Icon::Repeat,
                on(repeat_on),
                16.0,
                Some(Msg::ToggleRepeat),
                t
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if self.repeat == Repeat::One {
            centre = centre.push(
                text("1")
                    .size(11)
                    .font(body(600))
                    .color(col(t.accent_bright)),
            );
        }

        // right: volume, lyrics (later), queue, expand
        let right = container(
            row![
                self.volume_button(t, 16.0),
                icon_btn(Icon::Lyrics, off, 16.0, None, t),
                icon_btn(
                    Icon::Queue,
                    on(self.show_queue),
                    16.0,
                    Some(Msg::ToggleQueue),
                    t
                ),
                icon_btn(
                    Icon::CaretUp,
                    on(self.expanded),
                    16.0,
                    Some(Msg::ToggleExpand),
                    t
                ),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .align_right(Length::FillPortion(3));

        let controls = container(row![left, centre, right].align_y(Alignment::Center))
            .padding(pad(0.0, 16.0, 6.0, 16.0))
            .center_y(Length::Fill);

        // top: elapsed / seek bar / total
        let (pos, dur) = self
            .player
            .as_ref()
            .map_or((0.0, 0.0), |p| (p.position_secs(), p.duration_secs()));
        let frac = if dur > 0.0 {
            (pos / dur).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let shown = self.seek_drag.unwrap_or(frac);
        let seek_row = row![
            text(fmt_time(pos))
                .size(10)
                .font(body(500))
                .color(col(t.tertiary_label)),
            slider(0.0..=1.0, shown, Msg::SeekChange)
                .step(0.001_f32)
                .on_release(Msg::SeekRelease)
                .style(accent_slider(t, 4.0)),
            text(fmt_time(dur))
                .size(10)
                .font(body(500))
                .color(col(t.tertiary_label)),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let inner = column![
            container(seek_row).padding(pad(6.0, 20.0, 0.0, 20.0)),
            controls,
        ]
        .width(w)
        .height(PLAYER_H);

        stack![glass, inner].width(w).height(PLAYER_H).into()
    }
}

// ---------- widgets ----------

fn sidebar_item<'a>(
    route: Route,
    selected: bool,
    trailing: Option<Element<'a, Msg>>,
    t: Tokens,
) -> Element<'a, Msg> {
    let fg = if selected { t.label } else { t.secondary_label };
    let ic = if selected {
        col(t.accent)
    } else {
        col(t.tertiary_label)
    };

    // 3px glowing bar on the left edge of the active row.
    let bar = container(row![])
        .width(3)
        .height(22)
        .style(move |_: &Theme| container::Style {
            background: selected.then(|| Background::Color(col(t.accent_bright))),
            border: Border {
                radius: 2.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        });

    let mut r = row![
        bar,
        icons::icon(route_icon(route), 16.0, ic),
        text(route.title())
            .size(ty::BODY.size)
            .font(body(if selected { 600 } else { 500 }))
            .color(col(fg)),
    ]
    .spacing(11)
    .align_y(Alignment::Center);

    if let Some(tr) = trailing {
        r = r.push(gap(Length::Fill, Length::Shrink)).push(tr);
    }

    button(container(r).center_y(Length::Fill))
        .width(Length::Fill)
        .height(40)
        .padding(pad(0.0, 8.0, 0.0, 0.0))
        .style(move |_: &Theme, status: button::Status| {
            let bg = if selected {
                Some(rgba(t.selection))
            } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                Some(rgba(t.fill))
            } else {
                None
            };
            button::Style {
                background: bg.map(Background::Color),
                text_color: col(fg),
                border: Border {
                    radius: 12.0.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            }
        })
        .on_press(Msg::Go(route))
        .into()
}

fn icon_btn<'a>(i: Icon, color: Color, size: f32, msg: Option<Msg>, t: Tokens) -> Element<'a, Msg> {
    button(container(icons::icon(i, size, color)).center(Length::Fill))
        .width(34)
        .height(34)
        .padding(0)
        .style(ghost(t))
        .on_press_maybe(msg)
        .into()
}

/// Tile grid skeleton (squircle art + two caption bars per tile).
fn grid_skeleton(t: Tokens, main_w: f32, rows: usize, p: f32) -> Element<'static, Msg> {
    let cols = grid_cols(main_w);
    let pitch_y = TILE + 52.0 + GUT;
    let art = arr(t.fill.rgb, (t.fill.a * 1.6).min(1.0) * p);
    let bar = arr(t.fill.rgb, t.fill.a * p);

    let mut items = Vec::with_capacity(rows * cols * 3);
    for r in 0..rows {
        for c in 0..cols {
            let x = c as f32 * (TILE + GUT);
            let y = r as f32 * pitch_y;
            items.push(Squircle::new(x, y, TILE, TILE, 18.0).fill(art));
            items.push(Squircle::new(x, y + TILE + 14.0, TILE * 0.7, 10.0, 4.0).fill(bar));
            items.push(Squircle::new(x, y + TILE + 32.0, TILE * 0.42, 8.0, 3.0).fill(bar));
        }
    }
    shader(Layer { items })
        .width(cols as f32 * (TILE + GUT) - GUT)
        .height(rows as f32 * pitch_y - GUT)
        .into()
}

fn list_skeleton(t: Tokens, main_w: f32, p: f32) -> Element<'static, Msg> {
    let w = (main_w - 56.0).clamp(240.0, 760.0);
    let rows = 9;
    let fill = arr(t.fill.rgb, (t.fill.a * 1.6).min(1.0) * p);
    let items: Vec<Squircle> = (0..rows)
        .map(|i| Squircle::new(0.0, i as f32 * 60.0, w, 48.0, 14.0).fill(fill))
        .collect();
    shader(Layer { items })
        .width(w)
        .height(rows as f32 * 60.0 - 12.0)
        .into()
}

/// Speaker glyph for the current level: mute, half (< 60), full.
fn vol_icon(v: f32) -> Icon {
    if v <= 0.5 {
        Icon::VolumeMute
    } else if v < 60.0 {
        Icon::VolumeLow
    } else {
        Icon::Volume
    }
}

fn mix(a: Color, b: Color, k: f32) -> Color {
    Color::from_rgba(
        a.r + (b.r - a.r) * k,
        a.g + (b.g - a.g) * k,
        a.b + (b.b - a.b) * k,
        1.0,
    )
}

/// Slim accent-filled slider with a white handle that grows on hover/drag.
fn accent_slider(t: Tokens, thick: f32) -> impl Fn(&Theme, slider::Status) -> slider::Style {
    move |theme, status| {
        let mut s = slider::default(theme, status);
        let hot = matches!(status, slider::Status::Hovered | slider::Status::Dragged);
        s.rail.backgrounds = (
            Background::Color(col(t.accent_bright)),
            Background::Color(rgba(t.fill)),
        );
        s.rail.width = thick;
        s.rail.border.radius = (thick / 2.0).into();
        s.handle.shape = slider::HandleShape::Circle {
            radius: if hot { 9.0 } else { 7.0 },
        };
        s.handle.background = Background::Color(Color::WHITE);
        s.handle.border_width = 0.0;
        s
    }
}

fn fmt_bytes(b: u64) -> String {
    let mb = b as f64 / 1_048_576.0;
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else if mb >= 1.0 {
        format!("{mb:.1} MB")
    } else {
        format!("{} KB", b / 1024)
    }
}

fn lyrics_note<'a>(t: Tokens, label: String) -> Element<'a, Msg> {
    container(
        column![
            icons::icon(Icon::Lyrics, 36.0, col(t.tertiary_label)),
            text(label)
                .size(ty::BODY.size)
                .font(body(600))
                .color(col(t.tertiary_label)),
        ]
        .spacing(10)
        .align_x(Alignment::Center),
    )
    .center(Length::Fill)
    .into()
}

fn rect_glyph<'a>(w: f32, h: f32, outline: bool, t: Tokens) -> Element<'a, Msg> {
    container(row![])
        .width(w)
        .height(h)
        .style(move |_: &Theme| container::Style {
            background: (!outline).then(|| Background::Color(col(t.label))),
            border: Border {
                color: col(t.label),
                width: if outline { 1.0 } else { 0.0 },
                radius: 1.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

fn caption<'a>(glyph: Element<'a, Msg>, msg: Msg, close: bool, t: Tokens) -> Element<'a, Msg> {
    button(container(glyph).center(Length::Fill))
        .width(46)
        .height(TOOLBAR_H)
        .padding(0)
        .style(move |_: &Theme, status: button::Status| {
            let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let (bg, fg) = match (hot, close) {
                (true, true) => (Some(Color::from_rgb8(0xE8, 0x11, 0x23)), Color::WHITE),
                (true, false) => (Some(rgba(t.fill)), col(t.label)),
                (false, _) => (None, col(t.label)),
            };
            button::Style {
                background: bg.map(Background::Color),
                text_color: fg,
                border: Border::default(),
                ..button::Style::default()
            }
        })
        .on_press(msg)
        .into()
}

fn field_style(t: Tokens) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_, status| text_input::Style {
        background: Background::Color(rgba(t.surface)),
        border: Border {
            color: if matches!(status, text_input::Status::Focused { .. }) {
                with_alpha(col(t.accent), 0.55)
            } else {
                rgba(t.separator)
            },
            width: 1.0,
            radius: 14.0.into(),
        },
        icon: col(t.tertiary_label),
        placeholder: col(t.tertiary_label),
        value: col(t.label),
        selection: with_alpha(col(t.accent), 0.35),
    }
}

/// Filled accent pill; greyed out when `msg` is `None`.
fn accent_button<'a>(t: Tokens, label: &str, msg: Option<Msg>) -> Element<'a, Msg> {
    button(
        container(
            text(label.to_string())
                .size(ty::CALLOUT.size)
                .font(body(600))
                .color(Color::BLACK),
        )
        .center_x(Length::Shrink),
    )
    .padding(pad(9.0, 20.0, 9.0, 20.0))
    .style(move |_: &Theme, status: button::Status| {
        let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let off = matches!(status, button::Status::Disabled);
        button::Style {
            background: Some(Background::Color(if off {
                with_alpha(col(t.accent), 0.35)
            } else if hot {
                col(t.accent_bright)
            } else {
                col(t.accent)
            })),
            text_color: Color::BLACK,
            border: Border {
                radius: 9999.0.into(),
                ..Border::default()
            },
            ..button::Style::default()
        }
    })
    .on_press_maybe(msg)
    .into()
}

/// Outlined pill for secondary actions.
fn outline_button<'a>(t: Tokens, label: &str, msg: Option<Msg>) -> Element<'a, Msg> {
    button(
        text(label.to_string())
            .size(ty::CALLOUT.size)
            .font(body(600))
            .color(col(t.label)),
    )
    .padding(pad(9.0, 18.0, 9.0, 18.0))
    .style(move |_: &Theme, status: button::Status| {
        let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(Background::Color(if hot {
                rgba(t.fill)
            } else {
                rgba(t.surface)
            })),
            text_color: col(t.label),
            border: Border {
                color: rgba(t.separator),
                width: 1.0,
                radius: 9999.0.into(),
            },
            ..button::Style::default()
        }
    })
    .on_press_maybe(msg)
    .into()
}

fn prefs_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config"))
        })?;
    Some(base.join("halo").join("prefs.txt"))
}

fn repeat_from(n: u8) -> Repeat {
    match n {
        1 => Repeat::All,
        2 => Repeat::One,
        _ => Repeat::Off,
    }
}

fn section_title<'a>(t: Tokens, label: &str) -> Element<'a, Msg> {
    text(label.to_string())
        .size(18)
        .font(display(800))
        .color(col(t.label))
        .into()
}

/// Titled card holding a stack of preference rows, split by hairlines.
fn panel<'a>(t: Tokens, title: &str, rows: Vec<Element<'a, Msg>>) -> Element<'a, Msg> {
    let mut list = Column::new();
    for (i, r) in rows.into_iter().enumerate() {
        if i > 0 {
            list = list.push(
                container(
                    container(gap(Length::Fill, Length::Fixed(1.0)))
                        .style(fill_bg(rgba(t.separator))),
                )
                .padding(pad(0.0, 16.0, 0.0, 16.0)),
            );
        }
        list = list.push(r);
    }
    column![
        section_title(t, title),
        container(list).width(Length::Fill).style(card_style(
            rgba(t.surface),
            rgba(t.separator),
            16.0
        )),
    ]
    .spacing(10)
    .width(Length::Fill)
    .into()
}

fn pref<'a>(t: Tokens, title: &str, sub: &str, control: Element<'a, Msg>) -> Element<'a, Msg> {
    row![
        column![
            text(title.to_string())
                .size(ty::BODY.size)
                .font(body(600))
                .color(col(t.label)),
            text(sub.to_string())
                .size(ty::CAPTION.size)
                .font(body(400))
                .color(col(t.secondary_label)),
        ]
        .spacing(3)
        .width(Length::Fill),
        control,
    ]
    .spacing(12)
    .padding(pad(14.0, 16.0, 14.0, 16.0))
    .align_y(Alignment::Center)
    .into()
}

fn switch<'a>(t: Tokens, on: bool, msg: Msg) -> Element<'a, Msg> {
    let knob = container(row![])
        .width(20)
        .height(20)
        .style(fill_dot(Color::WHITE, 10.0));
    let track = if on {
        col(t.accent)
    } else {
        with_alpha(col(t.tertiary_label), 0.45)
    };
    let side = if on {
        pad(3.0, 3.0, 3.0, 21.0)
    } else {
        pad(3.0, 21.0, 3.0, 3.0)
    };
    button(container(knob).padding(side))
        .padding(0)
        .style(move |_: &Theme, _: button::Status| button::Style {
            background: Some(Background::Color(track)),
            border: Border {
                radius: 13.0.into(),
                ..Border::default()
            },
            ..button::Style::default()
        })
        .on_press(msg)
        .into()
}

fn segmented<'a>(t: Tokens, options: Vec<(&'static str, bool, Msg)>) -> Element<'a, Msg> {
    let mut r = Row::new().spacing(2);
    for (label, active, msg) in options {
        let ink = if active { Color::BLACK } else { col(t.label) };
        let bg = if active {
            col(t.accent)
        } else {
            Color::TRANSPARENT
        };
        r = r.push(
            button(
                text(label)
                    .size(ty::CALLOUT.size)
                    .font(body(600))
                    .color(ink),
            )
            .padding(pad(6.0, 12.0, 6.0, 12.0))
            .style(move |_: &Theme, _: button::Status| button::Style {
                background: Some(Background::Color(bg)),
                border: Border {
                    radius: 9999.0.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            })
            .on_press(msg),
        );
    }
    container(r)
        .padding(3)
        .style(card_style(rgba(t.fill), Color::TRANSPARENT, 9999.0))
        .into()
}

fn window_controls<'a>(t: Tokens) -> Element<'a, Msg> {
    row![
        caption(rect_glyph(10.0, 1.0, false, t), Msg::Minimize, false, t),
        caption(
            rect_glyph(10.0, 10.0, true, t),
            Msg::ToggleMaximize,
            false,
            t
        ),
        caption(text("\u{00D7}").size(22).into(), Msg::Close, true, t),
    ]
    .into()
}

fn empty_state<'a>(t: Tokens, icon: Icon, title: &str, sub: &str) -> Element<'a, Msg> {
    container(
        column![
            icons::icon(icon, 40.0, col(t.tertiary_label)),
            text(title.to_string())
                .size(18)
                .font(display(800))
                .color(col(t.label)),
            text(sub.to_string())
                .size(ty::CALLOUT.size)
                .font(body(400))
                .color(col(t.secondary_label)),
        ]
        .spacing(10)
        .align_x(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(pad(48.0, 0.0, 0.0, 0.0))
    .center_x(Length::Fill)
    .into()
}

fn retry_row<'a>(t: Tokens, msg: String, retry: Msg) -> Element<'a, Msg> {
    row![
        text(msg)
            .size(ty::CALLOUT.size)
            .color(col(t.secondary_label)),
        button(
            text("Retry")
                .size(ty::CALLOUT.size)
                .font(body(600))
                .color(col(t.label))
        )
        .padding(pad(6.0, 12.0, 6.0, 12.0))
        .style(ghost(t))
        .on_press(retry),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .into()
}

/// "Lithe & Don Toliver - Song" by "Lithe" -> ("Song", "Lithe & Don Toliver").
fn split_title(name: &str, artist: &str) -> (String, String) {
    match name.split_once(" - ") {
        Some((head, rest)) if head.to_lowercase().contains(&artist.to_lowercase()) => {
            (rest.to_string(), head.to_string())
        }
        _ => (name.to_string(), artist.to_string()),
    }
}

/// Global shortcuts: Alt+Left / Alt+Right for history, Ctrl/Cmd+F for Search, Esc to collapse.
fn on_event(event: Event, status: event::Status, _window: window::Id) -> Option<Msg> {
    let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event else {
        return None;
    };
    // Keys a text field already used (typing a space, moving by word) are left alone.
    let free = status == event::Status::Ignored;
    match key.as_ref() {
        keyboard::Key::Named(Named::Space) if free => Some(Msg::TogglePlay),
        keyboard::Key::Named(Named::ArrowRight) if free && modifiers.command() => Some(Msg::Next),
        keyboard::Key::Named(Named::ArrowLeft) if free && modifiers.command() => Some(Msg::Prev),
        keyboard::Key::Character(",") if modifiers.command() => Some(Msg::Go(Route::Settings)),
        keyboard::Key::Character("t") if modifiers.command() => Some(Msg::ToggleTheme),
        keyboard::Key::Named(Named::ArrowLeft) if modifiers.alt() => Some(Msg::Back),
        keyboard::Key::Named(Named::ArrowRight) if modifiers.alt() => Some(Msg::Forward),
        keyboard::Key::Named(Named::Escape) => Some(Msg::Collapse),
        keyboard::Key::Character("f") if modifiers.command() => Some(Msg::Go(Route::Search)),
        _ => None,
    }
}

pub fn run() -> iced::Result {
    iced::application(Halo::new, Halo::update, Halo::view)
        .title(APP_NAME)
        .font(fonts::DM_REGULAR)
        .font(fonts::DM_MEDIUM)
        .font(fonts::DM_SEMIBOLD)
        .font(fonts::SYNE_BOLD)
        .font(fonts::SYNE_EXTRABOLD)
        .default_font(Font {
            family: Family::Name(fonts::FAMILY),
            ..Font::DEFAULT
        })
        .window(window::Settings {
            size: Size::new(1280.0, 800.0),
            min_size: Some(Size::new(900.0, 600.0)),
            decorations: false,
            ..window::Settings::default()
        })
        .subscription(Halo::subscription)
        .theme(Halo::theme)
        .run()
}