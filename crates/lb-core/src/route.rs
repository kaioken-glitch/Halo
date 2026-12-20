/// Top-level destinations. Search is reached from the toolbar icon (or Ctrl/Cmd+F),
/// Settings is pinned at the bottom of the sidebar; neither is in `NAV`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Route {
    Home,
    Search,
    Library,
    Playlists,
    Recent,
    Settings,
}

impl Route {
    /// Sidebar order (Settings is pinned separately).
    pub const NAV: [Route; 4] = [Route::Home, Route::Library, Route::Playlists, Route::Recent];

    /// Sidebar label.
    pub const fn title(self) -> &'static str {
        match self {
            Route::Home => "Home",
            Route::Search => "Search",
            Route::Library => "Library",
            Route::Playlists => "Playlists",
            Route::Recent => "Recently Played",
            Route::Settings => "Settings",
        }
    }

    /// Big page title (Syne ExtraBold).
    pub const fn heading(self) -> &'static str {
        match self {
            Route::Home => "Home",
            Route::Search => "Search",
            Route::Library => "Library",
            Route::Playlists => "Playlists",
            Route::Recent => "History",
            Route::Settings => "Settings",
        }
    }

    /// Small uppercase line above the title.
    pub const fn eyebrow(self) -> &'static str {
        match self {
            Route::Home => "STREAM \u{00B7} DISCOVER",
            Route::Search => "FIND ANYTHING",
            Route::Library => "YOUR COLLECTION",
            Route::Playlists => "YOUR MUSIC",
            Route::Recent => "RECENTLY PLAYED",
            Route::Settings => "ACCOUNT & APP",
        }
    }

    pub const fn blurb(self) -> &'static str {
        match self {
            Route::Home => "Stream millions of songs \u{00B7} Discover new music daily",
            Route::Search => "Find songs, albums, artists and playlists.",
            Route::Library => "Your albums and downloads, in one place.",
            Route::Playlists => "Playlists you made or imported.",
            Route::Recent => "Everything you played lately.",
            Route::Settings => "Profile, playback, downloads and privacy.",
        }
    }
}
