//! Home shelves: which searches fill which row. Ported from the web app's section pools.
//! Pure data, so the UI and tests share it.

pub struct ShelfDef {
    pub id: &'static str,
    pub title: &'static str,
    /// Genre chip this shelf belongs to; `None` for the editorial shelves.
    pub genre: Option<&'static str>,
    pub badge: Option<&'static str>,
    pub queries: &'static [&'static str],
}

/// A shelf with the concrete queries to run today.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShelfPlan {
    pub id: &'static str,
    pub title: &'static str,
    pub badge: Option<&'static str>,
    pub queries: Vec<String>,
}

pub const DEFS: &[ShelfDef] = &[
    ShelfDef {
        id: "trending",
        title: "Trending Now",
        genre: None,
        badge: Some("HOT"),
        queries: &[
            "kendrick lamar not like us official audio",
            "sabrina carpenter espresso official video",
            "billie eilish birds of a feather official",
            "doja cat paint the town red official audio",
            "sza snooze official audio",
            "tyler the creator chromakopia official audio",
            "bad bunny moscow mule official audio",
            "burna boy city boys official video",
        ],
    },
    ShelfDef {
        id: "new-releases",
        title: "New Releases",
        genre: None,
        badge: Some("NEW"),
        queries: &[
            "kendrick lamar tv off official audio",
            "the weeknd hurry up tomorrow official audio",
            "don toliver lose my mind official audio",
            "central cee official audio",
            "asake official audio",
            "rema official audio",
        ],
    },
    ShelfDef {
        id: "afrobeats",
        title: "Afrobeats",
        genre: None,
        badge: None,
        queries: &[
            "burna boy last last official video",
            "wizkid essence official video",
            "davido fall official video",
            "rema calm down official audio",
            "asake organise official audio",
            "tems free mind official audio",
        ],
    },
    ShelfDef {
        id: "hip-hop",
        title: "Hip-Hop & Rap",
        genre: Some("Hip-Hop"),
        badge: None,
        queries: &[
            "kendrick lamar humble official audio",
            "j cole love yourz official audio",
            "drake gods plan official audio",
            "travis scott antidote official audio",
            "kanye west stronger official audio",
            "21 savage a lot official audio",
            "tyler the creator noid official audio",
            "central cee band4band official audio",
        ],
    },
    ShelfDef {
        id: "pop",
        title: "Pop Hits",
        genre: Some("Pop"),
        badge: None,
        queries: &[
            "harry styles as it was official video",
            "olivia rodrigo vampire official video",
            "dua lipa levitating official video",
            "the weeknd blinding lights official video",
            "ariana grande positions official video",
            "ed sheeran shape of you official video",
            "sia chandelier official video",
            "charlie puth attention official video",
        ],
    },
    ShelfDef {
        id: "rock",
        title: "Rock",
        genre: Some("Rock"),
        badge: None,
        queries: &[
            "arctic monkeys do i wanna know official video",
            "foo fighters best of you official video",
            "red hot chili peppers under the bridge official video",
            "nirvana smells like teen spirit official video",
            "the killers mr brightside official video",
            "linkin park in the end official video",
            "tame impala the less i know the better official video",
            "radiohead karma police official video",
        ],
    },
    ShelfDef {
        id: "jazz",
        title: "Jazz",
        genre: Some("Jazz"),
        badge: None,
        queries: &[
            "miles davis so what official audio",
            "john coltrane a love supreme official audio",
            "chet baker almost blue official audio",
            "dave brubeck take five official audio",
            "nina simone feeling good official audio",
            "ella fitzgerald summertime official audio",
            "louis armstrong what a wonderful world official audio",
            "norah jones come away with me official audio",
        ],
    },
    ShelfDef {
        id: "electronic",
        title: "Electronic & Dance",
        genre: Some("Electronic"),
        badge: None,
        queries: &[
            "daft punk get lucky official audio",
            "deadmau5 strobe official audio",
            "disclosure latch official audio",
            "flume never be like you official audio",
            "fred again bleu official audio",
            "bonobo kong official video",
            "jamie xx loud places official audio",
            "skrillex bangarang official video",
        ],
    },
    ShelfDef {
        id: "classical",
        title: "Classical",
        genre: Some("Classical"),
        badge: None,
        queries: &[
            "beethoven moonlight sonata official audio",
            "chopin nocturne op 9 no 2 official audio",
            "debussy clair de lune official audio",
            "bach cello suite no 1 official audio",
            "vivaldi four seasons spring official audio",
            "satie gymnopedie no 1 official audio",
            "mozart piano sonata no 11 official audio",
            "pachelbel canon in d official audio",
        ],
    },
    ShelfDef {
        id: "rnb",
        title: "R&B & Soul",
        genre: Some("R&B"),
        badge: None,
        queries: &[
            "sza kill bill official audio",
            "frank ocean nights official audio",
            "daniel caesar get you official audio",
            "brent faiyaz dead man walking official audio",
            "giveon heartbreak anniversary official audio",
            "alicia keys if i aint got you official audio",
            "erykah badu on and on official audio",
            "jorja smith blue lights official video",
        ],
    },
    ShelfDef {
        id: "blues",
        title: "Blues",
        genre: Some("Blues"),
        badge: None,
        queries: &[
            "bb king the thrill is gone official audio",
            "muddy waters hoochie coochie man official audio",
            "stevie ray vaughan pride and joy official audio",
            "eric clapton crossroads official audio",
            "buddy guy damn right ive got the blues official audio",
            "gary clark jr when my train pulls in official video",
        ],
    },
];

/// Shelves shown on "All".
const ALL_IDS: [&str; 4] = ["trending", "new-releases", "hip-hop", "pop"];
const ALL_QUERIES: usize = 2;
const GENRE_QUERIES: usize = 4;

/// `n` distinct queries starting at `day % len`, so Home changes daily without randomness.
fn rotate(pool: &[&str], n: usize, day: u64) -> Vec<String> {
    if pool.is_empty() {
        return Vec::new();
    }
    let start = (day % pool.len() as u64) as usize;
    (0..n.min(pool.len()))
        .map(|i| pool[(start + i) % pool.len()].to_string())
        .collect()
}

fn plan_of(def: &ShelfDef, n: usize, day: u64) -> ShelfPlan {
    ShelfPlan {
        id: def.id,
        title: def.title,
        badge: def.badge,
        queries: rotate(def.queries, n, day),
    }
}

/// Shelves for a genre chip. Unknown genres give an empty plan.
pub fn plan(genre: &str, day: u64) -> Vec<ShelfPlan> {
    if genre.eq_ignore_ascii_case("all") {
        return ALL_IDS
            .iter()
            .filter_map(|id| DEFS.iter().find(|d| d.id == *id))
            .map(|d| plan_of(d, ALL_QUERIES, day))
            .collect();
    }
    DEFS.iter()
        .filter(|d| d.genre.is_some_and(|g| g.eq_ignore_ascii_case(genre)))
        .map(|d| plan_of(d, GENRE_QUERIES, day))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_has_four_shelves_with_two_queries() {
        let p = plan("All", 0);
        assert_eq!(p.len(), 4);
        assert!(p.iter().all(|s| s.queries.len() == 2));
    }

    #[test]
    fn every_chip_genre_has_a_shelf() {
        for g in [
            "Hip-Hop",
            "Pop",
            "Rock",
            "Jazz",
            "Electronic",
            "Classical",
            "R&B",
            "Blues",
        ] {
            let p = plan(g, 3);
            assert_eq!(p.len(), 1, "{g}");
            assert_eq!(p[0].queries.len(), 4, "{g}");
        }
    }

    #[test]
    fn unknown_genre_is_empty() {
        assert!(plan("Polka", 0).is_empty());
    }

    #[test]
    fn rotation_changes_daily_and_never_repeats() {
        let a = plan("Pop", 0)[0].queries.clone();
        let b = plan("Pop", 1)[0].queries.clone();
        assert_ne!(a, b);
        let mut dedup = a.clone();
        dedup.sort();
        dedup.dedup();
        assert_eq!(dedup.len(), a.len());
    }

    #[test]
    fn rotation_wraps_around_the_pool() {
        let last_day = (DEFS[3].queries.len() - 1) as u64;
        let q = plan("Hip-Hop", last_day);
        assert_eq!(q[0].queries.len(), 4);
    }
}
