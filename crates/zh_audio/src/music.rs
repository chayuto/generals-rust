//! The music playlist of a side, shuffled, with next and previous
//! (`AudioManager::nextTrackName`, `prevTrackName`, `MilesAudioManager::nextMusicTrack`).

/// The `MusicTrack` names a side plays in a game: `Game_USA_01` .. for America, `Game_CHI_01`
/// for China, `Game_GLA_01` for the GLA. A side with no tracks plays all the game tracks.
pub fn game_tracks(all: &[String], side: &str) -> Vec<String> {
    let tag = match side.to_ascii_lowercase().as_str() {
        "america" | "usa" => "usa",
        "china" | "chi" => "chi",
        "gla" => "gla",
        _ => "",
    };
    let game: Vec<&String> = all
        .iter()
        .filter(|n| {
            n.to_ascii_lowercase().starts_with("game_")
                && !n.to_ascii_lowercase().contains("silent")
        })
        .collect();
    let mine: Vec<String> = game
        .iter()
        .filter(|n| !tag.is_empty() && n.to_ascii_lowercase().starts_with(&format!("game_{tag}_")))
        .map(|n| (*n).clone())
        .collect();
    if mine.is_empty() {
        game.into_iter().cloned().collect()
    } else {
        mine
    }
}

/// A shuffled play order over a set of tracks.
#[derive(Debug, Clone, Default)]
pub struct Playlist {
    tracks: Vec<String>,
    cursor: Option<usize>,
}

impl Playlist {
    /// `random(lo, hi)` is the audio random stream's `GameAudioRandomValue`.
    pub fn shuffled(mut tracks: Vec<String>, random: &mut dyn FnMut(i32, i32) -> i32) -> Self {
        // Fisher-Yates.
        for i in (1..tracks.len()).rev() {
            let j = random(0, i as i32) as usize;
            tracks.swap(i, j.min(i));
        }
        Playlist {
            tracks,
            cursor: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    pub fn tracks(&self) -> &[String] {
        &self.tracks
    }

    /// The track after the one playing, wrapping round; the first when none has played.
    pub fn next(&mut self) -> Option<&str> {
        if self.tracks.is_empty() {
            return None;
        }
        let i = self.cursor.map_or(0, |c| (c + 1) % self.tracks.len());
        self.cursor = Some(i);
        Some(&self.tracks[i])
    }

    /// The track before the one playing, wrapping round.
    pub fn previous(&mut self) -> Option<&str> {
        if self.tracks.is_empty() {
            return None;
        }
        let n = self.tracks.len();
        let i = self.cursor.map_or(n - 1, |c| (c + n - 1) % n);
        self.cursor = Some(i);
        Some(&self.tracks[i])
    }

    pub fn current(&self) -> Option<&str> {
        self.cursor.map(|c| self.tracks[c].as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Vec<String> {
        [
            "Track1",
            "Load_USA",
            "Silence",
            "Game_Silent",
            "Game_CHI_01",
            "Game_CHI_02",
            "Game_GLA_01",
            "Game_USA_01",
            "Game_USA_02",
            "Game_USA_03",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    #[test]
    fn a_side_plays_its_own_game_tracks() {
        assert_eq!(
            game_tracks(&names(), "America"),
            ["Game_USA_01", "Game_USA_02", "Game_USA_03"]
        );
        assert_eq!(
            game_tracks(&names(), "China"),
            ["Game_CHI_01", "Game_CHI_02"]
        );
        assert_eq!(game_tracks(&names(), "GLA"), ["Game_GLA_01"]);
        // Anything else: every game track but the silent one.
        assert_eq!(game_tracks(&names(), "Civilian").len(), 6);
    }

    #[test]
    fn the_shuffle_is_a_permutation_and_the_playlist_cycles() {
        let tracks: Vec<String> = (0..6).map(|i| format!("t{i}")).collect();
        let mut state = 12345u32;
        let mut rnd = |lo: i32, hi: i32| {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            lo + (state >> 8) as i32 % (hi - lo + 1)
        };
        let mut list = Playlist::shuffled(tracks.clone(), &mut rnd);
        let mut sorted = list.tracks().to_vec();
        sorted.sort();
        assert_eq!(sorted, tracks);
        let first_round: Vec<String> = (0..6).map(|_| list.next().unwrap().to_owned()).collect();
        assert_eq!(first_round, list.tracks());
        assert_eq!(list.next(), Some(first_round[0].as_str()), "it wraps");
        assert_eq!(list.previous(), Some(first_round[5].as_str()));
        assert!(Playlist::default().next().is_none());
    }
}
