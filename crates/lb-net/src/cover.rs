//! Cover art: download, disk cache, decode to a square RGBA bitmap.
//! Also the small runtime-agnostic helpers the UI needs (`sleep_ms`, `default_cover_dir`).

use std::fmt;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use crate::{Client, NetError};

/// Longest side we keep in memory (covers are shown at ~170 logical px).
const MAX_SIDE: u32 = 400;

/// A decoded, square-cropped cover. `rgba` is straight RGBA8, `width * height * 4` bytes.
#[derive(Clone)]
pub struct CoverImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl fmt::Debug for CoverImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CoverImage({}x{})", self.width, self.height)
    }
}

/// Where covers are cached on disk: `<OS cache dir>/<APP_NAME>/covers`.
pub fn default_cover_dir() -> PathBuf {
    use std::env;
    let base = if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        env::var_os("HOME").map(|h| PathBuf::from(h).join("Library").join("Caches"))
    } else {
        env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
    };
    base.unwrap_or_else(env::temp_dir)
        .join(lb_core::APP_NAME)
        .join("covers")
}

// ---- sleep that works on any executor (used for the search debounce) ----

struct SleepState {
    done: bool,
    waker: Option<Waker>,
}

struct Sleep(Arc<Mutex<SleepState>>);

impl Future for Sleep {
    type Output = ();
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let mut s = self.0.lock().unwrap();
        if s.done {
            Poll::Ready(())
        } else {
            s.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

/// Resolves after `ms` milliseconds. Uses a short-lived thread, so it doesn't depend on
/// which async runtime iced runs the task on.
pub fn sleep_ms(ms: u64) -> impl Future<Output = ()> + Send {
    let state = Arc::new(Mutex::new(SleepState {
        done: false,
        waker: None,
    }));
    let t = state.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(ms));
        let mut s = t.lock().unwrap();
        s.done = true;
        if let Some(w) = s.waker.take() {
            w.wake();
        }
    });
    Sleep(state)
}

// ---- cache + decode ----

fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Centre-crop to a square, then downscale to at most `MAX_SIDE`.
/// YouTube `hqdefault` thumbnails are 4:3 with black bars top and bottom, so for 4:3
/// the square is taken from the 16:9 picture inside the bars.
fn decode_cover(bytes: &[u8]) -> Result<CoverImage, NetError> {
    let img = image::load_from_memory(bytes).map_err(|e| NetError(format!("bad cover: {e}")))?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return Err(NetError("empty cover".into()));
    }
    let side = if (w as u64) * 3 == (h as u64) * 4 {
        h * 3 / 4
    } else {
        w.min(h)
    }
    .clamp(1, w.min(h));
    let sq = img.crop_imm((w - side) / 2, (h - side) / 2, side, side);
    let sq = if side > MAX_SIDE {
        sq.resize_exact(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle)
    } else {
        sq
    };
    let rgba = sq.to_rgba8();
    Ok(CoverImage {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

impl Client {
    /// Fetch a cover (disk-cached by URL) and decode it. Never blocks the async runtime.
    pub async fn cover(&self, url: &str) -> Result<CoverImage, NetError> {
        if url.is_empty() {
            return Err(NetError("no cover url".into()));
        }
        let path = self
            .inner
            .cover_dir
            .join(format!("{:016x}.img", fnv1a(url)));

        let cached = {
            let p = path.clone();
            tokio::task::spawn_blocking(move || std::fs::read(p).ok())
                .await
                .ok()
                .flatten()
        };

        let bytes = match cached {
            Some(b) => b,
            None => {
                let resp = self.inner.http.get(url).send().await?;
                if !resp.status().is_success() {
                    return Err(NetError(format!("cover HTTP {}", resp.status())));
                }
                let b = resp.bytes().await?.to_vec();
                // Best-effort cache write.
                let dir = self.inner.cover_dir.clone();
                let (p, copy) = (path.clone(), b.clone());
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = std::fs::write(p, copy);
                })
                .await;
                b
            }
        };

        let decoded = tokio::task::spawn_blocking(move || decode_cover(&bytes))
            .await
            .map_err(|e| NetError(e.to_string()))?;
        if decoded.is_err() {
            // A corrupt cache entry shouldn't stick around.
            let _ = std::fs::remove_file(&path);
        }
        decoded
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::task::Wake;

    struct Unpark(std::thread::Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    fn block_on<F: Future>(f: F) -> F::Output {
        let mut f = Box::pin(f);
        let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
        let mut cx = Context::from_waker(&waker);
        loop {
            if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
                return v;
            }
            std::thread::park();
        }
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = image::DynamicImage::ImageRgba8(image::RgbaImage::new(w, h));
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn hqdefault_is_cropped_inside_the_letterbox() {
        let c = decode_cover(&png(480, 360)).unwrap();
        assert_eq!((c.width, c.height), (270, 270));
        assert_eq!(c.rgba.len(), 270 * 270 * 4);
    }

    #[test]
    fn widescreen_is_centre_cropped_to_height() {
        let c = decode_cover(&png(320, 180)).unwrap();
        assert_eq!((c.width, c.height), (180, 180));
    }

    #[test]
    fn large_covers_are_downscaled() {
        let c = decode_cover(&png(1280, 720)).unwrap();
        assert_eq!((c.width, c.height), (MAX_SIDE, MAX_SIDE));
    }

    #[test]
    fn garbage_is_an_error_not_a_panic() {
        assert!(decode_cover(b"not an image").is_err());
    }

    #[test]
    fn sleep_waits_roughly_the_requested_time() {
        let t = std::time::Instant::now();
        block_on(sleep_ms(40));
        assert!(t.elapsed() >= Duration::from_millis(35));
    }

    #[test]
    fn cover_dir_is_namespaced() {
        let d = default_cover_dir();
        assert!(d.ends_with(std::path::Path::new(lb_core::APP_NAME).join("covers")));
    }

    #[test]
    fn fnv_is_stable_and_distinct() {
        assert_eq!(fnv1a("a"), fnv1a("a"));
        assert_ne!(fnv1a("a"), fnv1a("b"));
    }
}
