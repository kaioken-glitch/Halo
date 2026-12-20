//! Phosphor icons (MIT) embedded from `assets/icons/{regular,fill}`.
//! Tinted at draw time, so the SVGs keep `fill="currentColor"`.

use iced::widget::svg;
use iced::{Color, Element, Theme};

macro_rules! asset {
    ($p:literal) => {
        &include_bytes!(concat!("../../../assets/icons/", $p))[..]
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    House,
    Vinyl,
    Playlist,
    History,
    Gear,
    Search,
    PlayFill,
    PauseFill,
    SkipBack,
    SkipForward,
    Shuffle,
    Repeat,
    Volume,
    Download,
    Trash,
    VolumeLow,
    VolumeMute,
    Lyrics,
    Queue,
    CaretUp,
    CaretDown,
    CaretLeft,
    CaretRight,
    Sun,
    Moon,
}

impl Icon {
    fn bytes(self) -> &'static [u8] {
        match self {
            Icon::House => asset!("regular/house.svg"),
            Icon::Vinyl => asset!("regular/vinyl-record.svg"),
            Icon::Playlist => asset!("regular/playlist.svg"),
            Icon::History => asset!("regular/clock-counter-clockwise.svg"),
            Icon::Gear => asset!("regular/gear-six.svg"),
            Icon::Search => asset!("regular/magnifying-glass.svg"),
            Icon::PlayFill => asset!("fill/play-fill.svg"),
            Icon::PauseFill => asset!("fill/pause-fill.svg"),
            Icon::SkipBack => asset!("regular/skip-back.svg"),
            Icon::SkipForward => asset!("regular/skip-forward.svg"),
            Icon::Shuffle => asset!("regular/shuffle.svg"),
            Icon::Repeat => asset!("regular/repeat.svg"),
            Icon::Volume => asset!("regular/speaker-high.svg"),
            Icon::Download => asset!("regular/download-simple.svg"),
            Icon::Trash => asset!("regular/trash.svg"),
            Icon::VolumeLow => asset!("regular/speaker-low.svg"),
            Icon::VolumeMute => asset!("regular/speaker-x.svg"),
            Icon::Lyrics => asset!("regular/microphone-stage.svg"),
            Icon::Queue => asset!("regular/queue.svg"),
            Icon::CaretUp => asset!("regular/caret-up.svg"),
            Icon::CaretDown => asset!("regular/caret-down.svg"),
            Icon::CaretLeft => asset!("regular/caret-left.svg"),
            Icon::CaretRight => asset!("regular/caret-right.svg"),
            Icon::Sun => asset!("regular/sun.svg"),
            Icon::Moon => asset!("regular/moon.svg"),
        }
    }
}

pub fn icon<'a, M: 'a>(i: Icon, size: f32, color: Color) -> Element<'a, M> {
    svg(svg::Handle::from_memory(i.bytes()))
        .width(size)
        .height(size)
        .style(move |_: &Theme, _status: svg::Status| svg::Style { color: Some(color) })
        .into()
}