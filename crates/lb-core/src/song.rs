/// A playable track. Shared by the network client, audio engine, store and UI.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Song {
    /// `yt_<videoId>` for YouTube tracks, `local_*` for files on disk.
    pub id: String,
    pub youtube_id: String,
    pub name: String,
    pub artist: String,
    pub duration_secs: u32,
    /// Cover art URL.
    pub cover: String,
}

impl Song {
    /// `m:ss` (or `h:mm:ss`); empty when the duration is unknown.
    pub fn duration_label(&self) -> String {
        let s = self.duration_secs;
        match s {
            0 => String::new(),
            1..=3599 => format!("{}:{:02}", s / 60, s % 60),
            _ => format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(secs: u32) -> Song {
        Song {
            id: "yt_x".into(),
            youtube_id: "x".into(),
            name: "n".into(),
            artist: "a".into(),
            duration_secs: secs,
            cover: String::new(),
        }
    }

    #[test]
    fn duration_labels() {
        assert_eq!(song(0).duration_label(), "");
        assert_eq!(song(65).duration_label(), "1:05");
        assert_eq!(song(248).duration_label(), "4:08");
        assert_eq!(song(3725).duration_label(), "1:02:05");
    }
}
