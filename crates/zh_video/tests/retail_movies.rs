//! Retail test (skips without the game data): every `.bik` under the install is decoded in full,
//! picture and sound, and must decode with zero errors. Nothing from the movies is written to
//! the repository: a per movie line (frames, errors, an FNV-1a hash of the decoded RGBA bytes,
//! the PCM sample count) goes to the log file named by `ZH_VIDEO_LOG`
//! (default `$CARGO_TARGET_TMPDIR/zh_video_retail.log`).
//!
//! Environment: `ZH_VIDEO_ONLY=<text>` keeps only the movies whose path contains the text;
//! `ZH_VIDEO_DUMP=<dir>` writes the first, middle and last frame of each as PNG for a look
//! (delete them afterwards, they are retail pictures).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use zh_video::audio::AudioDecoder;
use zh_video::video::VideoDecoder;
use zh_video::{BinkFile, Tables};

fn find_movies(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            find_movies(&p, out);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("bik")) {
            out.push(p);
        }
    }
}

fn fnv(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *h = (*h ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                (c >> 1) ^ 0xEDB8_8320
            } else {
                c >> 1
            };
        }
    }
    !c
}

/// A PNG of RGBA bytes with uncompressed deflate blocks.
fn png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::new();
    for r in 0..h as usize {
        raw.push(0);
        raw.extend_from_slice(&rgba[r * w as usize * 4..(r + 1) * w as usize * 4]);
    }
    let mut z = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65535).peekable();
    while let Some(c) = chunks.next() {
        z.push(chunks.peek().is_none() as u8);
        z.extend_from_slice(&(c.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(c.len() as u16)).to_le_bytes());
        z.extend_from_slice(c);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10];
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

struct Report {
    line: String,
    errors: u32,
    frames: u32,
}

fn decode_movie(path: &Path, tables: &Arc<Tables>, dump: Option<&Path>) -> Report {
    let name = path.file_name().unwrap().to_string_lossy().to_string();
    let file = match BinkFile::open(path) {
        Ok(f) => f,
        Err(e) => {
            return Report {
                line: format!("{name} OPEN ERROR {e}"),
                errors: 1,
                frames: 0,
            }
        }
    };
    let mut vd = VideoDecoder::new(
        tables.clone(),
        file.revision,
        file.width,
        file.height,
        file.video_flags,
    )
    .unwrap();
    let mut ad = file
        .tracks
        .first()
        .map(|t| AudioDecoder::new(t.sample_rate, t.flags).unwrap());
    let (mut verr, mut aerr, mut pcm_total) = (0u32, 0u32, 0usize);
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut rgba = Vec::new();
    let mut reported_total = 0u64;
    // level and smoothness of the sound: noise from a wrong decode has a high difference ratio
    let (mut peak, mut sq, mut diff, mut prev) = (0i32, 0f64, 0f64, 0i32);
    for i in 0..file.frame_count {
        let parts = file.frame(i).unwrap();
        if let (Some(a), Some(pkt)) = (ad.as_mut(), parts.audio.first()) {
            let mut pcm = Vec::new();
            match a.decode_packet(pkt, &mut pcm) {
                Ok(r) => reported_total += r as u64,
                Err(_) => aerr += 1,
            }
            for &x in &pcm {
                peak = peak.max((x as i32).abs());
                sq += (x as f64) * (x as f64);
                diff += ((x as i32 - prev) as f64).abs();
                prev = x as i32;
            }
            pcm_total += pcm.len();
        }
        match vd.decode(parts.video) {
            Ok(()) => {
                vd.rgba(&mut rgba);
                fnv(&mut hash, &rgba);
                if let Some(d) = dump {
                    if i == 0 || i == file.frame_count / 2 || i == file.frame_count - 1 {
                        let p = d.join(format!("{name}_{i}.png"));
                        std::fs::write(p, png(file.width, file.height, &rgba)).unwrap();
                    }
                }
            }
            Err(e) => {
                if let (Some(d), true) = (dump, i == 0) {
                    vd.rgba(&mut rgba);
                    std::fs::write(
                        d.join(format!("{name}_{i}_err.png")),
                        png(file.width, file.height, &rgba),
                    )
                    .unwrap();
                }
                if verr == 0 {
                    eprintln!("{name}: frame {i}: {e}");
                }
                verr += 1;
            }
        }
    }
    let line = format!(
        "{name} rev={} {}x{} frames={} video_errors={verr} audio_errors={aerr} fnv={hash:016x} pcm_samples={pcm_total} reported_bytes={reported_total} peak={peak} rms={:.0} step_over_rms={:.2} tracks={}",
        file.revision as char,
        file.width,
        file.height,
        file.frame_count,
        (sq / pcm_total.max(1) as f64).sqrt(),
        (diff / pcm_total.max(1) as f64) / (sq / pcm_total.max(1) as f64).sqrt().max(1.0),
        file.tracks.len()
    );
    Report {
        line,
        errors: verr + aerr,
        frames: file.frame_count,
    }
}

#[test]
fn every_retail_movie_decodes_without_error() {
    let Some(dir) = zh_common::install_dirs::retail_data_dir() else {
        zh_common::retail_skip!("no retail data");
        return;
    };
    let tables = match Tables::load(&dir) {
        Ok(t) => Arc::new(t),
        Err(e) => panic!("tables: {e}"),
    };
    let mut movies = Vec::new();
    find_movies(&dir, &mut movies);
    movies.sort();
    if let Ok(only) = std::env::var("ZH_VIDEO_ONLY") {
        movies.retain(|m| m.to_string_lossy().contains(&only));
    }
    let dump = std::env::var_os("ZH_VIDEO_DUMP").map(PathBuf::from);
    if let Some(d) = &dump {
        std::fs::create_dir_all(d).unwrap();
    }
    let jobs = std::sync::Mutex::new(movies.clone());
    let reports = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| loop {
                let Some(m) = jobs.lock().unwrap().pop() else {
                    break;
                };
                let r = decode_movie(&m, &tables, dump.as_deref());
                reports.lock().unwrap().push(r);
            });
        }
    });
    let mut reports = reports.into_inner().unwrap();
    reports.sort_by(|a, b| a.line.cmp(&b.line));
    let log = std::env::var_os("ZH_VIDEO_LOG")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("zh_video_retail.log"));
    let mut f = std::fs::File::create(&log).unwrap();
    for r in &reports {
        writeln!(f, "{}", r.line).unwrap();
    }
    let frames: u32 = reports.iter().map(|r| r.frames).sum();
    let errors: u32 = reports.iter().map(|r| r.errors).sum();
    eprintln!(
        "{} movies, {frames} frames, {errors} errors; log {}",
        reports.len(),
        log.display()
    );
    assert_eq!(errors, 0, "see {}", log.display());
}

#[test]
fn the_player_seeks_and_plays_in_step_with_its_clock() {
    let Some(dir) = zh_common::install_dirs::retail_data_dir() else {
        zh_common::retail_skip!("no retail data");
        return;
    };
    let tables = Arc::new(Tables::load(&dir).expect("tables"));
    let path = dir.join("Data/Movies/VS_small.bik");
    if !path.is_file() {
        return;
    }
    let mut p = zh_video::MoviePlayer::open(&path, tables.clone()).unwrap();
    assert_eq!((p.width(), p.height(), p.frame_count()), (96, 120, 71));
    assert!(p.audio_format().is_none());
    // frame 10 by playing to it, and again by seeking back from frame 40
    p.play();
    assert!(!p.advance(0.0) || p.shown_frame().is_some());
    p.advance(10.0 / 30.0 + 0.001);
    assert_eq!(p.shown_frame(), Some(10));
    let sequential = p.rgba().to_vec();
    assert_eq!(sequential.len(), 96 * 120 * 4);
    let at40 = p.frame_at_time(40.0 / 30.0 + 0.001).to_vec();
    assert_ne!(at40, sequential);
    let seeked = p.frame_at_time(10.0 / 30.0 + 0.001).to_vec();
    assert_eq!(seeked, sequential);
    // playing on to the end finishes it, and play() starts it over
    p.set_clock(100.0);
    assert!(p.is_finished());
    assert_eq!(p.errors, 0);
    p.play();
    assert!(p.is_playing() && p.shown_frame().is_none());
}
