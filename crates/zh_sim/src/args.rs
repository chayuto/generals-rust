//! The command line of `zh-sim`.

pub const USAGE: &str = "\
usage: zh-sim <replay> [--frames N] [--dump-crc-sections] [--keep-going]
              [--trace-crc DIR [--trace-frame N]]

  <replay>             a replay file, or the name of one in the user data
                       directory's Replays folder
  --frames N           logic frames to play (default: the replay's frame count)
  --dump-crc-sections  print the running CRC after each section at every checkpoint
  --keep-going         play on past unported code instead of stopping at the first
  --trace-crc DIR      write every transfer of the checkpoints (of frame N only, with
                       --trace-frame) into DIR, as the reference's dumps are laid out;
                       a build with --features call-sites also names the line of the
                       port that made each (scripts/crc_diff.py)

The installed game is read from $ZH_DIR (default ~/Games/generalszh), the user data
from $ZH_USER_DIR (default ~/Library/Application Support/GeneralsX/GeneralsZH).

exit status: 0 played with nothing unported reached; 1 could not run;
             2 reached unported code, so the checkpoints cannot be trusted";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Args {
    pub replay: String,
    pub frames: Option<u32>,
    pub dump_crc_sections: bool,
    pub keep_going: bool,
    pub trace_crc: Option<String>,
    pub trace_frame: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Help,
    Play(Args),
}

pub fn parse(words: impl IntoIterator<Item = String>) -> Result<Command, String> {
    let mut words = words.into_iter();
    let mut args = Args::default();
    let mut replay = None;
    while let Some(word) = words.next() {
        match word.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--frames" => {
                let value = words.next().ok_or("--frames needs a number")?;
                let frames = value
                    .parse()
                    .map_err(|_| format!("--frames: `{value}` is not a number of frames"))?;
                args.frames = Some(frames);
            }
            "--dump-crc-sections" => args.dump_crc_sections = true,
            "--keep-going" => args.keep_going = true,
            "--trace-crc" => {
                args.trace_crc = Some(words.next().ok_or("--trace-crc needs a directory")?);
            }
            "--trace-frame" => {
                let value = words.next().ok_or("--trace-frame needs a number")?;
                let frame = value
                    .parse()
                    .map_err(|_| format!("--trace-frame: `{value}` is not a frame"))?;
                args.trace_frame = Some(frame);
            }
            option if option.starts_with('-') => return Err(format!("unknown option {option}")),
            _ if replay.is_some() => return Err(format!("unexpected argument {word}")),
            _ => replay = Some(word),
        }
    }
    args.replay = replay.ok_or("no replay named")?;
    if args.trace_frame.is_some() && args.trace_crc.is_none() {
        return Err("--trace-frame needs --trace-crc".to_owned());
    }
    Ok(Command::Play(args))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(words: &[&str]) -> Result<Command, String> {
        parse(words.iter().map(|w| (*w).to_owned()))
    }

    #[test]
    fn a_replay_alone_plays_it_whole() {
        let expected = Args {
            replay: "game.rep".to_owned(),
            ..Args::default()
        };
        assert_eq!(run(&["game.rep"]), Ok(Command::Play(expected)));
    }

    #[test]
    fn a_trace_names_a_directory_and_may_name_a_frame() {
        let Ok(Command::Play(args)) = run(&["a.rep", "--trace-crc", "out", "--trace-frame", "300"])
        else {
            panic!("not parsed");
        };
        assert_eq!(args.trace_crc.as_deref(), Some("out"));
        assert_eq!(args.trace_frame, Some(300));
        assert!(run(&["a.rep", "--trace-frame", "300"]).is_err());
    }

    #[test]
    fn options_come_before_or_after_the_replay() {
        let expected = Args {
            replay: "a b.rep".to_owned(),
            frames: Some(3000),
            dump_crc_sections: true,
            keep_going: true,
            ..Args::default()
        };
        let words = [
            "--frames",
            "3000",
            "a b.rep",
            "--dump-crc-sections",
            "--keep-going",
        ];
        assert_eq!(run(&words), Ok(Command::Play(expected)));
        assert_eq!(run(&["x", "--help"]), Ok(Command::Help));
    }

    #[test]
    fn mistakes_are_refused() {
        for words in [
            &[][..],
            &["--frames", "10"],
            &["a.rep", "--frames"],
            &["a.rep", "--frames", "-1"],
            &["a.rep", "--frames", "ten"],
            &["a.rep", "b.rep"],
            &["a.rep", "--dump"],
        ] {
            assert!(run(words).is_err(), "{words:?}");
        }
    }
}
