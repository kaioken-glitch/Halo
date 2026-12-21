<p align="center">
  <img src="assets/halo-black-hole.gif" alt="Looping monochrome black-hole logo" width="360">
</p>

<h1 align="center">HALO</h1>
<p align="center"><strong>Your music, in orbit.</strong><br>A desktop music player built with Rust.</p>

<p align="center">DISCOVER &nbsp; / &nbsp; LISTEN &nbsp; / &nbsp; COLLECT</p>

---

## The experience

Halo brings music discovery, playback, and your personal collection into one focused desktop app.

### Find your next favorite

- Search songs, artists, and albums from the Home page.
- Browse featured shelves and narrow discovery by genre.
- Open playlist links to import their tracks.
- See cover art and track details as you explore.

### Settle in and listen

- Stream tracks through the built-in player.
- Build a listening queue, jump between tracks, and seek through playback.
- Shuffle, repeat, and adjust volume without leaving the page.
- Open lyrics when they are available.

### Keep your music close

- Save tracks to your library for later listening.
- Create playlists, add or remove tracks, and play a whole playlist.
- Revisit your listening history or clear it when you like.

### Make it yours

- Sign in or create an account to sync playlists, library, and history.
- Switch between light and dark themes.
- Review your profile, playlist count, server connection, and app version in Settings.
- Move around with keyboard shortcuts, including `Ctrl`/`Cmd` + `F` for search.

---

## How the app is put together

The desktop shell is an [Iced](https://github.com/iced-rs/iced) app. It talks to a local Axum service for discovery and account-backed features, while a dedicated audio engine handles playback.

```text
HALO desktop
  └─ lb-ui       screens, navigation, player controls
      ├─ lb-core     songs, routes, shelves, and shared app state
      ├─ lb-audio    queue, playback, and audio decoding
      ├─ lb-net      service client, authentication, lyrics, and cover cache
      ├─ lb-server   search, stream cache, downloads, and account API
      ├─ lb-design   typography, theme tokens, and motion
      └─ lb-gfx      custom GPU materials and glass surfaces
```

### Project map

| Path | Responsibility |
| --- | --- |
| `src/` | Desktop entry point and process lifecycle |
| `crates/lb-ui/` | Window shell, pages, and interaction |
| `crates/lb-core/` | Shared music and navigation models |
| `crates/lb-audio/` | Playback engine and queue |
| `crates/lb-net/` | HTTP client, sign-in, lyrics, and cached artwork |
| `crates/lb-server/` | Local API, search, streaming, and account endpoints |
| `crates/lb-design/` | Design tokens, fonts, and animation primitives |
| `crates/lb-gfx/` | GPU-backed glass and surface effects |

---

## Run it locally

### You will need

- Rust stable (the workspace toolchain is configured in `rust-toolchain.toml`).
- `yt-dlp` available on your `PATH`, or its location set with `YT_DLP`.
- A Supabase project with its PostgreSQL connection string and client credentials.

### Configure

Copy `.env.example` to `.env`, then fill in `SUPABASE_URL` and `SUPABASE_ANON_KEY`. The local service also requires `DATABASE_URL` (a Supabase PostgreSQL session-pooler URL); add it to `.env`. Keep `.env` private and never commit it.

### Start in development

Run the service and desktop app in separate terminals:

```sh
cargo run -p lb-server
```

```sh
cargo run
```

In release builds, the desktop app starts the bundled `lb-server` process when one is not already listening on port `3001`.

---

<p align="center"><strong>HALO</strong> &nbsp;·&nbsp; A little more space between you and the noise.</p>
