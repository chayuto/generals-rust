//! The movies outside a game over the installed game: the intro before the main menu, with its
//! sound going to a null output and counted, and a campaign mission's briefing movie. Skips
//! without the retail files.

use zh_app::input_chain::InputEvent;
use zh_app::movie_ui::MOVIE_TEXTURE_ID;
use zh_app::program::Program;
use zh_app::retail::Retail;
use zh_app::shell_menus::Kind;
use zh_app::sound::AudioConfig;

const DT: f32 = 1.0 / 30.0;

fn retail() -> Option<Retail> {
    let mut retail = Retail::open().ok()?;
    zh_common::install_dirs::retail_data_dir()?;
    retail.audio = AudioConfig {
        enabled: true,
        null_output: true,
        master: 1.0,
    };
    Some(retail)
}

fn frames(p: &mut Program, n: usize) {
    for _ in 0..n {
        p.tick(DT).unwrap();
    }
}

/// Whether the frame the program draws carries a movie's picture.
fn draws_a_movie(p: &mut Program) -> bool {
    p.frame(800, 600, |_, extras| {
        extras
            .overlay_textures
            .iter()
            .any(|t| t.id == MOVIE_TEXTURE_ID)
    })
    .unwrap()
}

#[test]
fn the_intro_plays_with_sound_before_the_menu_and_can_be_skipped() {
    let Some(retail) = retail() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let mut p = Program::new(&retail, 800, 600).unwrap();
    assert!(!p.movie_up(), "nothing plays until the intro is asked for");
    p.start_intro();
    assert!(p.movie_up());
    frames(&mut p, 45);
    assert!(draws_a_movie(&mut p));
    let s = p.movies.as_ref().unwrap().stats;
    eprintln!("intro so far: {s:?}");
    assert_eq!(s.started, 1);
    assert!(s.pictures > 10 && s.audio_frames > 10_000, "{s:?}");
    // The menus do not hear the keys while the intro plays.
    let top = p.shell.top().map(|t| t.kind);
    p.input(InputEvent::KeyDown(
        zh_app::keys::code_of("KEY_ESC").unwrap(),
    ));
    assert_eq!(p.shell.top().map(|t| t.kind), top);
    // Escape skipped the logo, and the sizzle reel starts at once; a click then ends the intro.
    assert_eq!(
        p.movies.as_ref().unwrap().current_name(),
        Some("Sizzle"),
        "the skip went to the next movie"
    );
    frames(&mut p, 30);
    assert!(p.movies.as_ref().unwrap().stats.audio_frames > s.audio_frames);
    p.input(InputEvent::LeftDown { x: 5, y: 5 });
    assert!(!p.movie_up());
    assert!(!draws_a_movie(&mut p));
    frames(&mut p, 5);
}

#[test]
fn a_campaign_mission_plays_its_movie_before_the_briefing() {
    let Some(retail) = retail() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let user = std::env::temp_dir().join(format!("zh_movie_menu_{}", std::process::id()));
    std::fs::create_dir_all(&user).unwrap();
    let mut p = Program::new(&retail, 800, 600).unwrap();
    p.draw_game = false;
    p.shell.data.user_dir = user.to_string_lossy().into_owned();
    frames(&mut p, 10);
    for name in ["ButtonSinglePlayer", "ButtonUSA", "ButtonMedium"] {
        let w = p.shell.find_window(name).unwrap();
        let (x, y) = p.shell.centre_of(w);
        p.input(InputEvent::MouseMove { x, y });
        p.input(InputEvent::LeftDown { x, y });
        p.input(InputEvent::LeftUp { x, y });
        frames(&mut p, 40);
    }
    frames(&mut p, 60);
    assert_eq!(p.shell.top().unwrap().kind, Kind::Briefing);
    let label = p
        .shell
        .data
        .campaign
        .current_mission()
        .unwrap()
        .movie_label
        .clone();
    eprintln!("the first mission's movie: {label}");
    assert!(!label.is_empty());
    let m = p.movies.as_ref().unwrap();
    assert!(m.is_busy() || m.stats.started == 1, "the movie started");
    assert!(p.movie_up() && draws_a_movie(&mut p));
    // The briefing's countdown has not started under the movie.
    let wait = p.briefing_wait.unwrap();
    frames(&mut p, 30);
    assert_eq!(p.briefing_wait, Some(wait));
    assert!(p.movies.as_ref().unwrap().stats.audio_frames > 0);
    // A click skips the movie and the briefing counts down.
    p.input(InputEvent::LeftDown { x: 5, y: 5 });
    assert!(!p.movie_up());
    frames(&mut p, 30);
    assert!(p.briefing_wait.unwrap() < wait);
    std::fs::remove_dir_all(&user).ok();
}
