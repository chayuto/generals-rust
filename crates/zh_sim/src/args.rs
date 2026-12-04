//! The command line of `zh-sim`.

pub const USAGE: &str = "\
usage: zh-sim <replay> [--frames N] [--dump-crc-sections] [--keep-going] [--fail-on-gaps]
              [--trace-crc DIR [--trace-frame N|A:B] [--trace-objects ID,ID] [--trace-rng]
                           [--trace-heap]]

  <replay>             a replay file, or the name of one in the user data
                       directory's Replays folder
  --frames N           logic frames to play (default: the replay's frame count)
  --dump-crc-sections  print the running CRC after each section at every checkpoint
  --keep-going         play on past unported code instead of stopping at the first
  --fail-on-gaps       exit 3 when the run reached a hidden gap: a refused re-entrant
                       module call that no C++ reason accounts for
                       (zh_logic::sim::reentry_is_accounted) or an AI seam method
                       answered by a constant (zh_logic::ai::seams::is_tap); each
                       offender is printed with its site and count
  --trace-crc DIR      write every transfer of the checkpoints (of frame N only, or of
                       every frame A..B, with --trace-frame; --trace-objects ID,ID
                       keeps only those objects') into DIR, as the reference's dumps
                       are laid out; a build with --features call-sites also names the
                       line of the port that made each (scripts/crc_diff.py,
                       scripts/obj_trace.py)
  --trace-rng          with --trace-crc, also write every logic random draw between two
                       frames' CRC points (range, result, calling line) to fFFFF.rng;
                       needs --features call-sites (scripts/rng_trace.py)
  --trace-heap         with --trace-crc, also write the sleepy update heap, entry by
                       entry in array order, at each traced frame to fFFFF.heap
                       (scripts/heap_trace.py)

The installed game is read from $ZH_DIR (default ~/Games/generalszh), the user data
from $ZH_USER_DIR (default ~/Library/Application Support/GeneralsX/GeneralsZH).

exit status: 0 played with nothing unported reached; 1 could not run;
             2 reached unported code, so the checkpoints cannot be trusted;
             3 reached a hidden gap (only with --fail-on-gaps; named before 2)";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Args {
    pub replay: String,
    pub frames: Option<u32>,
    pub dump_crc_sections: bool,
    pub keep_going: bool,
    pub fail_on_gaps: bool,
    pub trace_crc: Option<String>,
    /// First and last frame traced (a checkpoint only, if it is one, when a single frame).
    pub trace_frame: Option<(u32, u32)>,
    pub trace_objects: Vec<u32>,
    pub trace_rng: bool,
    pub trace_heap: bool,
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
            "--fail-on-gaps" => args.fail_on_gaps = true,
            "--trace-rng" => args.trace_rng = true,
            "--trace-heap" => args.trace_heap = true,
            "--trace-crc" => {
                args.trace_crc = Some(words.next().ok_or("--trace-crc needs a directory")?);
            }
            "--trace-frame" => {
                let value = words.next().ok_or("--trace-frame needs a frame or A:B")?;
                let bad = || format!("--trace-frame: `{value}` is not a frame or A:B");
                let (first, last) = value.split_once(':').unwrap_or((&value, &value));
                let first: u32 = first.parse().map_err(|_| bad())?;
                let last: u32 = last.parse().map_err(|_| bad())?;
                if last < first {
                    return Err(bad());
                }
                args.trace_frame = Some((first, last));
            }
            "--trace-objects" => {
                let value = words.next().ok_or("--trace-objects needs object ids")?;
                for id in value.split(',').filter(|id| !id.is_empty()) {
                    args.trace_objects.push(
                        id.parse()
                            .map_err(|_| format!("--trace-objects: `{id}` is not an object id"))?,
                    );
                }
            }
            option if option.starts_with('-') => return Err(format!("unknown option {option}")),
            _ if replay.is_some() => return Err(format!("unexpected argument {word}")),
            _ => replay = Some(word),
        }
    }
    args.replay = replay.ok_or("no replay named")?;
    if (args.trace_frame.is_some() || !args.trace_objects.is_empty() || args.trace_rng || args.trace_heap) && args.trace_crc.is_none() {
        return Err("--trace-frame, --trace-objects and --trace-rng need --trace-crc".to_owned());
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
        assert_eq!(args.trace_frame, Some((300, 300)));
        assert!(run(&["a.rep", "--trace-frame", "300"]).is_err());
    }

    #[test]
    fn a_trace_may_name_a_range_of_frames_and_some_objects() {
        let Ok(Command::Play(args)) = run(&[
            "a.rep",
            "--trace-crc",
            "out",
            "--trace-frame",
            "3301:3400",
            "--trace-objects",
            "519,520",
        ]) else {
            panic!("not parsed");
        };
        assert_eq!(args.trace_frame, Some((3301, 3400)));
        assert_eq!(args.trace_objects, vec![519, 520]);
        assert!(run(&["a.rep", "--trace-crc", "o", "--trace-frame", "9:3"]).is_err());
        assert!(run(&["a.rep", "--trace-crc", "o", "--trace-objects", "x"]).is_err());
        assert!(run(&["a.rep", "--trace-objects", "5"]).is_err());
    }

    #[test]
    fn rng_draws_are_traced_into_the_trace_directory() {
        let Ok(Command::Play(args)) = run(&["a.rep", "--trace-crc", "out", "--trace-rng"]) else {
            panic!("not parsed");
        };
        assert!(args.trace_rng);
        assert!(run(&["a.rep", "--trace-rng"]).is_err());
    }

    #[test]
    fn the_heap_is_traced_into_the_trace_directory() {
        let Ok(Command::Play(args)) = run(&["a.rep", "--trace-crc", "out", "--trace-heap"]) else {
            panic!("not parsed");
        };
        assert!(args.trace_heap);
        assert!(run(&["a.rep", "--trace-heap"]).is_err());
    }

    #[test]
    fn fail_on_gaps_is_an_option_of_its_own() {
        let Ok(Command::Play(args)) = run(&["a.rep", "--fail-on-gaps"]) else {
            panic!("not a play command");
        };
        assert!(args.fail_on_gaps && !args.keep_going);
        let Ok(Command::Play(args)) = run(&["a.rep"]) else {
            panic!("not a play command");
        };
        assert!(!args.fail_on_gaps);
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
