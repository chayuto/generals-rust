//! Movies in the app: the reference's `VideoPlayer`/`Display::playMovie`/`InGameUI::playMovie`
//! over [`zh_video::MoviePlayer`].
//!
//! - [`MovieHost::open_player`]: a `Video.ini` name to a player, looking for the file where
//!   `BinkVideoPlayer::open` does (`Data/<language>/Movies/<file>.bik`, then `Data/Movies/`).
//! - [`MovieHost::play_fullscreen`] and [`MovieHost::play_radar`]: `Display::playMovie` and
//!   `InGameUI::playMovie`, the two script actions. [`MovieHost::play_intro`] queues the logos
//!   that play at the start; [`MovieHost::play_campaign_movie`] is the call for the campaign
//!   screens' briefing and victory movies.
//! - [`MovieHost::update`]: one client frame: the clock moves, the picture and the sound follow,
//!   a finished movie ends (`Display::stopMovie`) and the next in the queue starts.
//! - [`MovieHost::input`]: Escape or a click ends a full screen movie, and a full screen movie
//!   takes every input (as the reference's modal movie loop does).
//! - [`MovieHost::overlay`]: the picture as overlay quads, over the whole screen or in the radar
//!   window. The picture is a dynamic overlay texture.
//!
//! Finished movies are listed in [`MovieHost::completed`] for the app to tell the script engine
//! (`ScriptEngine::notifyOfCompletedVideo`, which `VIDEO_HAS_COMPLETED` reads).

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use zh_render::{Image, OverlayQuad, DYNAMIC_TEXTURE_BASE};
use zh_video::{MoviePlayer, Tables};

use crate::input_chain::InputEvent;

/// The overlay texture id of the playing movie's picture.
pub const MOVIE_TEXTURE_ID: u64 = DYNAMIC_TEXTURE_BASE;

/// The key that skips a full screen movie (`GameClient::isMovieAbortRequested`).
fn is_escape(code: u8) -> bool {
    crate::keys::code_of("KEY_ESC") == Some(code)
}

/// Where a movie is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MovieMode {
    /// The whole screen (`Display::playMovie`); input is the movie's.
    Fullscreen,
    /// The radar window (`InGameUI::playMovie`); the game goes on.
    Radar,
}

/// What takes the PCM of a movie's sound: the game's audio output, when there is one.
pub trait MovieAudioSink {
    /// Interleaved 16 bit samples of a movie's track, to be played in order as they arrive.
    fn queue(&mut self, sample_rate: u32, channels: usize, pcm: &[i16]);
    /// The movie ended or was skipped: drop what is queued.
    fn stop(&mut self);
    /// How many seconds of the queued sound have been played, when the output can tell. The
    /// movie's clock then follows the sound instead of the frame times, which keeps picture and
    /// sound together.
    fn position_secs(&self) -> Option<f64> {
        None
    }
    /// Seconds of queued sound the output has still to play.
    fn pending_secs(&self) -> f64 {
        0.0
    }
    /// The speech volume (`0.0` to `1.0`) the movie's sound follows: `AudioAffect_Speech`.
    fn set_volume(&mut self, _speech: f32) {}
}

/// How far ahead of the clock the sound is decoded, so the output never runs dry while the clock
/// follows it.
const AUDIO_LEAD_SECS: f64 = 0.25;

/// `Intro::update`'s wait between the logo and the sizzle reel (`doAsyncWait(1000)`).
pub const INTRO_WAIT_SECS: f32 = 1.0;

/// What the host has done, for the headless reports and the tests.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MovieStats {
    /// Movies that started playing.
    pub started: u32,
    /// Pictures that were new on a client frame.
    pub pictures: u64,
    /// Sample frames handed to the sound sink (a frame is one sample of every channel).
    pub audio_frames: u64,
    /// Chunks handed to the sound sink.
    pub audio_chunks: u32,
}

struct Request {
    name: String,
    mode: MovieMode,
    /// Seconds to wait before it starts, once the one before it has ended.
    delay: f32,
}

struct Playing {
    name: String,
    mode: MovieMode,
    player: MoviePlayer,
    image: Image,
    has_picture: bool,
}

/// The movies of a game: the `Video.ini` names, the open movie and the queue behind it.
pub struct MovieHost {
    game_dir: PathBuf,
    language: String,
    /// `Video.ini`: internal name (lower case) to the file's name without its extension.
    videos: BTreeMap<String, String>,
    tables: Option<Arc<Tables>>,
    current: Option<Playing>,
    queue: VecDeque<Request>,
    /// Seconds left of the wait before the first request of the queue.
    wait: Option<f32>,
    /// Seconds a finished picture has waited for the sound to play out.
    finish_wait: f32,
    pub audio: Option<Box<dyn MovieAudioSink>>,
    /// The speech volume the sound follows.
    speech_volume: f32,
    pub stats: MovieStats,
    /// Movies that ended or were skipped since the last [`MovieHost::take_completed`].
    completed: Vec<String>,
    /// Why movies could not play, for the log.
    pub problems: Vec<String>,
}

impl MovieHost {
    /// `videos` maps `Video.ini` names to their `Filename`.
    pub fn new(game_dir: impl Into<PathBuf>, videos: BTreeMap<String, String>) -> MovieHost {
        MovieHost {
            game_dir: game_dir.into(),
            language: "English".to_string(),
            videos: videos
                .into_iter()
                .map(|(k, v)| (k.to_ascii_lowercase(), v))
                .collect(),
            tables: None,
            current: None,
            queue: VecDeque::new(),
            wait: None,
            finish_wait: 0.0,
            audio: None,
            speech_volume: 1.0,
            stats: MovieStats::default(),
            completed: Vec::new(),
            problems: Vec::new(),
        }
    }

    pub fn set_language(&mut self, language: &str) {
        self.language = language.to_string();
    }

    /// The speech volume (`AudioManager::getVolume(AudioAffect_Speech)`) the movies' sound follows.
    pub fn set_speech_volume(&mut self, speech: f32) {
        self.speech_volume = speech;
    }

    /// The file of a `Video.ini` name, where `BinkVideoPlayer::open` looks first, then the plain
    /// `Data/Movies` folder, then the folder an install of the base game keeps its movies in.
    pub fn movie_path(&self, name: &str) -> Option<PathBuf> {
        let file = self.videos.get(&name.to_ascii_lowercase())?;
        let dirs = [
            format!("Data/{}/Movies", self.language),
            "Data/Movies".to_string(),
            "ZH_Generals/Data/Movies".to_string(),
        ];
        dirs.iter()
            .find_map(|d| find_file(&self.game_dir.join(d), &format!("{file}.bik")))
    }

    fn tables(&mut self) -> Result<Arc<Tables>, String> {
        if self.tables.is_none() {
            self.tables = Some(Arc::new(Tables::load(&self.game_dir)?));
        }
        Ok(Arc::clone(self.tables.as_ref().unwrap()))
    }

    /// `VideoPlayer::open`: a player for a `Video.ini` name, not started.
    pub fn open_player(&mut self, name: &str) -> Result<MoviePlayer, String> {
        let path = self
            .movie_path(name)
            .ok_or_else(|| format!("no movie file for \"{name}\""))?;
        let tables = self.tables()?;
        MoviePlayer::open(&path, tables).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// `Display::playMovie`: the movie takes the screen, replacing the one that plays.
    pub fn play_fullscreen(&mut self, name: &str) {
        self.stop();
        self.queue.clear();
        self.wait = None;
        self.queue.push_back(Request {
            name: name.to_string(),
            mode: MovieMode::Fullscreen,
            delay: 0.0,
        });
        self.start_next();
    }

    /// `InGameUI::playMovie`: the movie plays in the radar window.
    pub fn play_radar(&mut self, name: &str) {
        self.stop();
        self.queue.clear();
        self.wait = None;
        self.queue.push_back(Request {
            name: name.to_string(),
            mode: MovieMode::Radar,
            delay: 0.0,
        });
        self.start_next();
    }

    /// The movies of the start of the game, as `Intro` runs them: the publisher's logo, a wait
    /// of a second, then the sizzle reel. The logo has no hold of its own in the reference: it
    /// ends with its last frame. Only names whose file exists are queued.
    pub fn play_intro(&mut self) {
        self.stop();
        self.queue.clear();
        self.wait = None;
        let mut first = true;
        for name in ["EALogoMovie", "Sizzle"] {
            if self.movie_path(name).is_some() {
                self.queue.push_back(Request {
                    name: name.to_string(),
                    mode: MovieMode::Fullscreen,
                    delay: if first { 0.0 } else { INTRO_WAIT_SECS },
                });
                first = false;
            }
        }
        // The wait belongs between two movies: a sizzle reel on its own starts at once.
        if let Some(r) = self.queue.front_mut() {
            r.delay = 0.0;
        }
        self.start_next();
    }

    /// For the campaign screens: a mission's briefing, a victory or an ending movie by its
    /// `Video.ini` name, queued behind what plays.
    pub fn play_campaign_movie(&mut self, name: &str) {
        if name.is_empty() {
            return;
        }
        self.queue.push_back(Request {
            name: name.to_string(),
            mode: MovieMode::Fullscreen,
            delay: 0.0,
        });
        if self.current.is_none() {
            self.start_next();
        }
    }

    fn start_next(&mut self) {
        while self.current.is_none() {
            match self.queue.front() {
                None => return,
                Some(r) if r.delay > 0.0 => {
                    self.wait = Some(r.delay);
                    return;
                }
                Some(_) => {}
            }
            self.wait = None;
            let Some(r) = self.queue.pop_front() else {
                return;
            };
            match self.open_player(&r.name) {
                Ok(mut player) => {
                    player.play();
                    self.stats.started += 1;
                    self.finish_wait = 0.0;
                    let (w, h) = (player.width() as usize, player.height() as usize);
                    self.current = Some(Playing {
                        name: r.name,
                        mode: r.mode,
                        player,
                        image: Image {
                            width: w as u32,
                            height: h as u32,
                            rgba: Vec::new(),
                        },
                        has_picture: false,
                    });
                }
                Err(e) => {
                    // The reference's `Display::playMovie` returns when the stream is null:
                    // nothing plays, and the script's completion condition never comes.
                    self.problems.push(e);
                }
            }
        }
    }

    /// Everything ends: the movie that plays and the ones behind it.
    pub fn cancel(&mut self) {
        self.stop();
        self.queue.clear();
        self.wait = None;
    }

    /// `Display::stopMovie`: the movie ends, and its name is reported complete.
    pub fn stop(&mut self) {
        if let Some(p) = self.current.take() {
            self.completed.push(p.name);
            if let Some(a) = self.audio.as_mut() {
                a.stop();
            }
        }
    }

    pub fn is_playing(&self) -> bool {
        self.current.is_some()
    }

    /// A movie plays or one is queued behind a wait.
    pub fn is_busy(&self) -> bool {
        self.current.is_some() || !self.queue.is_empty()
    }

    /// The screen and the input are the movies': a full screen movie plays, or the next one of
    /// a queue is about to (the wait between the intro's two). A radar movie never is.
    pub fn is_modal(&self) -> bool {
        match &self.current {
            Some(p) => p.mode == MovieMode::Fullscreen,
            None => self
                .queue
                .front()
                .is_some_and(|r| r.mode == MovieMode::Fullscreen),
        }
    }

    /// A full screen movie plays: it takes the input and the screen.
    pub fn is_fullscreen(&self) -> bool {
        matches!(&self.current, Some(p) if p.mode == MovieMode::Fullscreen)
    }

    /// The `Video.ini` name playing, if any (`Display::getCurrentlyPlayingMovie`).
    pub fn current_name(&self) -> Option<&str> {
        self.current.as_ref().map(|p| p.name.as_str())
    }

    /// The frame of the movie on screen.
    pub fn shown_frame(&self) -> Option<u32> {
        self.current.as_ref().and_then(|p| p.player.shown_frame())
    }

    /// The names that finished since the last call.
    pub fn take_completed(&mut self) -> Vec<String> {
        std::mem::take(&mut self.completed)
    }

    /// One client frame of `dt` seconds. Returns true when the picture changed.
    pub fn update(&mut self, dt: f32) -> bool {
        if let Some(audio) = self.audio.as_mut() {
            audio.set_volume(self.speech_volume);
        }
        let Some(p) = self.current.as_mut() else {
            // The wait between two queued movies.
            if let Some(w) = self.wait {
                if w - dt > 0.0 {
                    self.wait = Some(w - dt);
                } else {
                    self.wait = None;
                    if let Some(r) = self.queue.front_mut() {
                        r.delay = 0.0;
                    }
                    self.start_next();
                }
            }
            return false;
        };
        // The clock follows the sound while there is sound still to come; once the whole track
        // is decoded the wall clock finishes the picture.
        let heard = self
            .audio
            .as_ref()
            .and_then(|a| a.position_secs())
            .filter(|_| p.player.audio_format().is_some() && !p.player.audio_done());
        let changed = match heard {
            Some(t) => p.player.set_clock(t),
            None => p.player.advance(dt as f64),
        };
        if changed {
            p.image.rgba.clear();
            p.image.rgba.extend_from_slice(p.player.rgba());
            p.has_picture = true;
            self.stats.pictures += 1;
        }
        if let Some(audio) = self.audio.as_mut() {
            if let Some((rate, channels)) = p.player.audio_format() {
                p.player.prefetch_audio(p.player.clock() + AUDIO_LEAD_SECS);
                let mut pcm = Vec::new();
                p.player.take_audio(&mut pcm);
                if !pcm.is_empty() {
                    self.stats.audio_frames += (pcm.len() / channels.max(1)) as u64;
                    self.stats.audio_chunks += 1;
                    audio.queue(rate, channels, &pcm);
                }
            }
        }
        if p.player.is_finished() {
            // Let the sound play out (the picture ends with the last frame, the sound a little
            // after it), but not for ever if the output has stopped.
            let pending = self.audio.as_ref().map_or(0.0, |a| a.pending_secs());
            self.finish_wait += dt;
            if pending <= 0.01 || self.finish_wait > 1.0 {
                self.stop();
                self.start_next();
            }
        }
        changed
    }

    /// A device event. Escape or a click skips a full screen movie; while one plays, every
    /// event is taken (returns true).
    pub fn input(&mut self, event: &InputEvent) -> bool {
        if !self.is_modal() {
            return false;
        }
        let skip = matches!(
            event,
            InputEvent::LeftDown { .. } | InputEvent::RightDown { .. }
        ) || matches!(event, InputEvent::KeyDown(k) if is_escape(*k));
        if skip {
            // `Intro::skipCurrentIntroStage`: the movie ends and the wait after it is skipped.
            self.stop();
            self.wait = None;
            if let Some(r) = self.queue.front_mut() {
                r.delay = 0.0;
            }
            self.start_next();
        }
        true
    }

    /// The picture as overlay quads for a screen of `width` by `height`, and the image its
    /// texture ([`MOVIE_TEXTURE_ID`]) holds. A full screen movie is drawn over a black screen,
    /// as large as fits with its shape kept; a radar movie fills `radar` (left, top, width,
    /// height) in the same way. `None` when no picture is ready for the mode.
    pub fn overlay(
        &self,
        width: i32,
        height: i32,
        radar: Option<(i32, i32, i32, i32)>,
    ) -> Option<(Vec<OverlayQuad>, &Image)> {
        let p = self.current.as_ref().filter(|p| p.has_picture)?;
        let (x, y, w, h) = match p.mode {
            MovieMode::Fullscreen => (0, 0, width, height),
            MovieMode::Radar => radar?,
        };
        let (iw, ih) = (p.image.width as f32, p.image.height as f32);
        let scale = (w as f32 / iw).min(h as f32 / ih);
        let (dw, dh) = (iw * scale, ih * scale);
        let (dx, dy) = (
            x as f32 + (w as f32 - dw) / 2.0,
            y as f32 + (h as f32 - dh) / 2.0,
        );
        Some((
            vec![
                OverlayQuad::fill(x as f32, y as f32, w as f32, h as f32, [0.0, 0.0, 0.0, 1.0]),
                OverlayQuad {
                    rect: [dx, dy, dx + dw, dy + dh],
                    uv: [0.0, 0.0, 1.0, 1.0],
                    color: [1.0; 4],
                    texture: Some(MOVIE_TEXTURE_ID),
                    rotated: false,
                },
            ],
            &p.image,
        ))
    }
}

/// A file of `dir` by name, matched without case.
fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name))
        .map(|e| e.path())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host() -> Option<MovieHost> {
        let dir = zh_common::install_dirs::retail_data_dir()?;
        let videos = [
            ("EALogoMovie", "EA_LOGO"),
            ("Sizzle", "sizzle_review"),
            ("VSSmall", "VS_small"),
            ("Missing", "no_such_movie"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        Some(MovieHost::new(dir, videos))
    }

    #[test]
    fn names_resolve_to_files_in_the_install() {
        let Some(h) = host() else { return };
        assert!(h.movie_path("EALogoMovie").is_some());
        assert!(h.movie_path("vssmall").is_some());
        assert!(h.movie_path("Missing").is_none());
        assert!(h.movie_path("NotInVideoIni").is_none());
    }

    #[test]
    fn a_movie_plays_to_its_end_and_reports_complete() {
        let Some(mut h) = host() else { return };
        h.play_fullscreen("VSSmall");
        assert!(h.is_fullscreen());
        assert_eq!(h.current_name(), Some("VSSmall"));
        let mut frames = 0;
        while h.is_playing() && frames < 1000 {
            h.update(1.0 / 30.0);
            frames += 1;
        }
        assert!(!h.is_playing());
        // 71 frames at 30 a second
        assert!((70..=76).contains(&frames), "{frames}");
        assert_eq!(h.take_completed(), vec!["VSSmall".to_string()]);
        assert!(h.problems.is_empty());
    }

    #[test]
    fn escape_or_a_click_skips_and_the_next_in_the_queue_starts() {
        let Some(mut h) = host() else { return };
        h.play_intro();
        // the logo, then the sizzle reel behind it
        assert_eq!(h.current_name(), Some("EALogoMovie"));
        h.update(0.5);
        let (quads, image) = h.overlay(1280, 720, None).expect("a picture");
        assert_eq!((image.width, image.height), (720, 486));
        assert_eq!(quads.len(), 2);
        // the picture keeps its shape: 720x486 in 1280x720 is 1.48:1 and fits by height
        let r = quads[1].rect;
        assert!((r[3] - r[1] - 720.0).abs() < 0.01 && r[0] > 0.0);
        // other input is swallowed
        assert!(h.input(&InputEvent::MouseMove { x: 3, y: 3 }));
        assert!(h.is_playing());
        let esc = InputEvent::KeyDown(crate::keys::code_of("KEY_ESC").unwrap());
        assert!(h.input(&esc));
        assert_eq!(h.current_name(), Some("Sizzle"));
        assert!(h.input(&esc));
        assert!(!h.is_playing());
        assert!(!h.input(&InputEvent::LeftDown { x: 1, y: 1 }));
        assert_eq!(
            h.take_completed(),
            vec!["EALogoMovie".to_string(), "Sizzle".to_string()]
        );
    }

    #[test]
    fn a_radar_movie_fills_the_radar_window_and_leaves_the_input_alone() {
        let Some(mut h) = host() else { return };
        h.play_radar("VSSmall");
        assert!(h.is_playing() && !h.is_fullscreen());
        assert!(!h.input(&InputEvent::LeftDown { x: 1, y: 1 }));
        h.update(0.1);
        assert!(h.overlay(1280, 720, None).is_none());
        let (quads, _) = h.overlay(1280, 720, Some((1000, 500, 200, 200))).unwrap();
        let r = quads[1].rect;
        // 96x120 portrait in a square window: full height, centred
        assert!((r[3] - r[1] - 200.0).abs() < 0.01);
        assert!(r[0] > 1000.0 && r[2] < 1200.0);
    }

    #[derive(Default)]
    struct Heard {
        samples: usize,
        rate: u32,
        channels: usize,
        stopped: bool,
        position: f64,
    }

    struct FakeSink(std::sync::Arc<std::sync::Mutex<Heard>>); // determinism-ok: a test double, presentation only

    impl MovieAudioSink for FakeSink {
        fn queue(&mut self, sample_rate: u32, channels: usize, pcm: &[i16]) {
            let mut h = self.0.lock().unwrap();
            h.samples += pcm.len();
            h.rate = sample_rate;
            h.channels = channels;
        }
        fn stop(&mut self) {
            self.0.lock().unwrap().stopped = true;
        }
        fn position_secs(&self) -> Option<f64> {
            Some(self.0.lock().unwrap().position)
        }
    }

    #[test]
    fn the_sound_goes_to_the_sink_and_its_position_drives_the_picture() {
        let Some(mut h) = host() else { return };
        let heard = std::sync::Arc::new(std::sync::Mutex::new(Heard::default()));
        h.audio = Some(Box::new(FakeSink(heard.clone())));
        h.play_fullscreen("EALogoMovie");
        // no sound heard yet: the clock stays at the start, whatever the frame time
        h.update(1.0);
        assert_eq!(h.shown_frame(), Some(0));
        heard.lock().unwrap().position = 1.0;
        h.update(0.0);
        assert_eq!(h.shown_frame(), Some(30));
        {
            let g = heard.lock().unwrap();
            assert_eq!((g.rate, g.channels), (48000, 2));
            // about a second of stereo, in whole transform blocks
            assert!(g.samples >= 2 * 44_000, "{}", g.samples);
        }
        h.stop();
        assert!(heard.lock().unwrap().stopped);
    }

    #[test]
    fn the_intro_waits_a_second_between_the_logo_and_the_sizzle_reel() {
        let Some(mut h) = host() else { return };
        h.play_intro();
        let mut seconds = 0.0;
        while h.current_name() == Some("EALogoMovie") && seconds < 60.0 {
            h.update(1.0 / 30.0);
            seconds += 1.0 / 30.0;
        }
        // The logo has ended: nothing plays, the screen is still the movies', and a click that
        // comes in the wait starts the sizzle reel at once.
        assert_eq!(h.current_name(), None);
        assert!(h.is_modal() && h.is_busy());
        h.update(0.5);
        assert_eq!(h.current_name(), None);
        h.update(0.6);
        assert_eq!(h.current_name(), Some("Sizzle"));
        assert!(!h.is_busy() || h.is_playing());

        h.play_intro();
        let esc = InputEvent::KeyDown(crate::keys::code_of("KEY_ESC").unwrap());
        assert!(h.input(&esc));
        assert_eq!(h.current_name(), Some("Sizzle"));
        // Skipping the last movie leaves the host idle and the input free.
        assert!(h.input(&esc));
        assert!(!h.is_busy() && !h.is_modal());
        assert!(!h.input(&esc));
    }

    #[test]
    fn a_movies_sound_plays_on_the_mixer_and_the_mixer_sets_the_clock() {
        let Some(mut h) = host() else { return };
        let mut out = zh_audio::AudioOutput::null(44100);
        h.audio = Some(Box::new(crate::movie_sound::MixerMovieSink::new(
            std::sync::Arc::clone(&out.mixer),
            1.0,
        )));
        h.play_fullscreen("EALogoMovie");
        for _ in 0..60 {
            h.update(1.0 / 30.0);
            out.advance_null(1.0 / 30.0);
        }
        let s = h.stats;
        assert_eq!(s.started, 1);
        // Two seconds of sound at 48 kHz (and a little ahead of the clock) went to the sink.
        assert!(s.audio_frames >= 90_000, "{s:?}");
        assert!(s.pictures > 20, "{s:?}");
        // The output played what it was given at the output's rate, and the picture follows it
        // (the mixer resampled 48 kHz to 44.1 kHz): one frame of the sound has been heard for
        // each picture, give or take the one in flight.
        let frame = h.shown_frame().unwrap();
        assert!((55..=61).contains(&frame), "frame {frame}");
        eprintln!("movie sound: rms {} peak {}", out.null_rms(), out.null_peak);
        assert!(out.null_peak > 0.0);
        h.stop();
        assert_eq!(out.mixer.lock().unwrap().voice_count(), 0);
    }

    #[test]
    fn an_unknown_name_plays_nothing() {
        let Some(mut h) = host() else { return };
        h.play_fullscreen("Missing");
        assert!(!h.is_playing());
        assert_eq!(h.problems.len(), 1);
        assert!(h.take_completed().is_empty());
    }
}
