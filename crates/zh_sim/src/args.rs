//! The command line of `zh-sim`.

pub const USAGE: &str = "\
usage: zh-sim <replay> [--frames N] [--dump-crc-sections] [--keep-going]

  <replay>             a replay file, or the name of one in the user data
                       directory's Replays folder
  --frames N           logic frames to play (default: the replay's frame count)
  --dump-crc-sections  print the running CRC after each section at every checkpoint
  --keep-going         play on past unported code instead of stopping at the first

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
            option if option.starts_with('-') => return Err(format!("unknown option {option}")),
            _ if replay.is_some() => return Err(format!("unexpected argument {word}")),
            _ => replay = Some(word),
        }
    }
    args.replay = replay.ok_or("no replay named")?;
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
    fn options_come_before_or_after_the_replay() {
        let expected = Args {
            replay: "a b.rep".to_owned(),
            frames: Some(3000),
            dump_crc_sections: true,
            keep_going: true,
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
