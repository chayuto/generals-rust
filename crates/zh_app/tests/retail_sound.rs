//! The game's sound over the retail files: real events decode to buffers that are not silent
//! (nothing is played), and a replay run through the app plays sounds into a null output. Skips
//! without the retail files (`ZH_DIR`, `ZH_USER_DIR`).

use std::sync::Arc;

use zh_app::retail::Retail;
use zh_app::sound::AudioConfig;
use zh_assets::client_ini::audio::{AT_MUSIC, AT_SOUND_EFFECT, AT_STREAMING};
use zh_audio::event::AudioEventRTS;
use zh_audio::library::{ArchiveSource, SoundLibrary};
use zh_common::random_value::PrngState;

const REPLAY: &str = "macos_2p_vanilla_map.rep";

#[test]
fn real_events_decode_to_buffers_that_are_not_silent() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let loader = retail.loader();
    let client = &loader.stores.client;
    let settings = client.audio_settings.clone();
    assert!(
        !client.audio_events.is_empty(),
        "no audio events were parsed"
    );
    let mut library = SoundLibrary::new(Box::new(ArchiveSource(Arc::clone(&retail.fs))), 0);
    let mut rng = PrngState::new();
    rng.init_random_with_seed(5);

    // The type and control bits are where the manager looks for them: unit voices are `VOICE`
    // sounds of one player, a weapon's shots are world sounds that can be shrouded.
    let voices: Vec<_> = client
        .audio_events
        .iter()
        .filter(|(k, _)| k.ends_with("voiceselect"))
        .collect();
    assert!(voices.len() > 50, "{} select voices", voices.len());
    let marked = voices
        .iter()
        .filter(|(_, i)| i.type_flags & zh_audio::event::ST_VOICE != 0)
        .count();
    assert!(
        marked * 10 >= voices.len() * 9,
        "{marked} of {} are VOICE",
        voices.len()
    );
    let shots = client
        .audio_events
        .get("gattlingtankweapon")
        .expect("the gattling tank's shot");
    assert!(
        shots.type_flags & zh_audio::event::ST_WORLD != 0
            && shots.max_distance > shots.min_distance
    );

    // Every 25th sound effect and dialog event, and the named ones the game plays at once.
    let mut names: Vec<&String> = client
        .audio_events
        .iter()
        .filter(|(_, i)| i.sound_type == AT_SOUND_EFFECT || i.sound_type == AT_STREAMING)
        .map(|(k, _)| k)
        .collect();
    names.sort();
    let mut chosen: Vec<String> = names.iter().step_by(25).map(|n| (*n).clone()).collect();
    chosen.push(client.misc_audio.gui_click_sound.to_ascii_lowercase());
    chosen.push(
        client
            .misc_audio
            .radar_structure_under_attack_sound
            .to_ascii_lowercase(),
    );
    let mut checked = 0;
    let mut silent = Vec::new();
    let mut missing = Vec::new();
    let mut localized = 0;
    for name in &chosen {
        let Some(info) = client.audio_events.get(name) else {
            continue;
        };
        if info.sounds.is_empty() && info.filename.is_empty() {
            continue;
        }
        let mut ev = AudioEventRTS::new(&info.audio_name);
        ev.info = Some(Arc::new(info.clone()));
        let lib = &library;
        let exists = |p: &str| lib.exists(p);
        ev.generate_filename(&settings, "English", &mut rng, &exists);
        if ev.filename.contains("\\English\\") {
            localized += 1;
        }
        match library.get(&ev.filename) {
            None => missing.push(ev.filename.clone()),
            Some(s) => {
                checked += 1;
                if s.peak() < 0.001 || s.frames() == 0 {
                    silent.push(ev.filename.clone());
                }
                assert!(
                    s.rate >= 8000 && s.rate <= 48000,
                    "{} at {}",
                    ev.filename,
                    s.rate
                );
            }
        }
    }
    eprintln!(
        "decoded {checked} events' files ({localized} localized); {} missing, {} silent",
        missing.len(),
        silent.len()
    );
    assert!(checked >= 20, "only {checked} files decoded");
    assert!(silent.is_empty(), "silent: {silent:?}");
    assert!(missing.len() * 20 <= checked, "missing: {missing:?}");
    // The failures of the library are decode errors of files that exist.
    assert!(
        library.failures.iter().all(|f| f.contains("not found")),
        "{:?}",
        &library.failures[..library.failures.len().min(3)]
    );
}

#[test]
fn a_music_track_decodes_from_mp3() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let loader = retail.loader();
    let client = &loader.stores.client;
    let s = &client.audio_settings;
    let mut library = SoundLibrary::new(Box::new(ArchiveSource(Arc::clone(&retail.fs))), 0);
    let mut tried = 0;
    for info in client
        .audio_events
        .values()
        .filter(|i| i.sound_type == AT_MUSIC)
    {
        let path = format!("{}\\{}\\{}", s.audio_root, s.music_folder, info.filename);
        if !library.exists(&path) {
            continue;
        }
        tried += 1;
        let sound = library
            .get(&path)
            .unwrap_or_else(|| panic!("{path} did not decode"));
        eprintln!(
            "{path}: {} Hz, {} channels, {:.0} s, peak {:.2}",
            sound.rate,
            sound.channels,
            sound.duration_ms() / 1000.0,
            sound.peak()
        );
        assert!(sound.duration_ms() > 10_000.0 && sound.peak() > 0.05);
        break;
    }
    if tried == 0 {
        zh_common::retail_skip!("no music track is installed");
    }
}

#[test]
fn a_replay_through_the_app_plays_sounds_into_a_null_output() {
    let Ok(mut retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Ok(bytes) = retail.replay_bytes(REPLAY) else {
        zh_common::retail_skip!("no replay {REPLAY}");
        return;
    };
    retail.audio = AudioConfig {
        enabled: true,
        null_output: true,
        master: 1.0,
    };
    let (mut app, _) = retail.start_replay(&bytes, 640, 360, true).unwrap();
    assert!(app.sound.is_some(), "no sound was made");
    // The first shots of this replay come after 13000 frames.
    app.run_logic_frames(16000, 1.0 / 30.0, 40000).unwrap();
    let sound = app.sound.as_ref().unwrap();
    eprintln!("{}", sound.summary());
    let stats = &sound.manager.stats;
    assert!(stats.played > 0, "nothing played in 16000 frames");
    assert!(sound.report.fire > 0, "no weapon fire sound");
    assert!(sound.output.null_peak > 0.0, "the mix was silent");
    assert!(sound.output.null_peak <= 1.0);
    // Nothing the replay asked for is an event the INI does not have.
    assert!(
        stats.unknown_events.len() <= 3,
        "unknown events: {:?}",
        stats.unknown_events
    );
}
