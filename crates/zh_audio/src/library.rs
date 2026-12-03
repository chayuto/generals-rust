//! Where the sound files come from, and the cache of decoded buffers (`AudioFileCache`,
//! `Common/Audio/GameAudio.h`; `MilesAudioManager::loadFileForRead`).
//!
//! The cache keeps the decoded buffers up to a byte budget and drops the oldest first. The
//! reference's cache is `AudioSettings::m_maxCacheSize` bytes of the files as they sit on disk
//! (ADPCM); a decoded buffer is several times bigger, so the budget here is the larger of that
//! and [`MIN_CACHE_BYTES`].

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use crate::decode::{decode, extension_of, Sound};

/// The smallest budget of decoded samples.
pub const MIN_CACHE_BYTES: usize = 192 * 1024 * 1024;

/// A place sound files are read from.
pub trait SoundSource {
    fn exists(&self, path: &str) -> bool;
    fn read(&self, path: &str) -> Option<Vec<u8>>;
}

/// The mounted archives (`TheFileSystem`).
pub struct ArchiveSource(pub Arc<zh_common::io::big_file_system::BigFileSystem>);

impl SoundSource for ArchiveSource {
    fn exists(&self, path: &str) -> bool {
        use zh_common::io::archive_file_system::ArchiveFilter;
        self.0.does_file_exist(path, 0, ArchiveFilter::All) != 0
    }
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        use zh_common::io::archive_file_system::ArchiveFilter;
        self.0
            .open_file(path, 0, ArchiveFilter::All)
            .map(|f| f.as_bytes().to_vec())
    }
}

/// No files: every event is silent.
pub struct NoSource;

impl SoundSource for NoSource {
    fn exists(&self, _: &str) -> bool {
        false
    }
    fn read(&self, _: &str) -> Option<Vec<u8>> {
        None
    }
}

/// An in-memory set of files, for tests.
#[derive(Default)]
pub struct MemorySource(pub BTreeMap<String, Vec<u8>>);

impl SoundSource for MemorySource {
    fn exists(&self, path: &str) -> bool {
        self.0.contains_key(&path.to_ascii_lowercase())
    }
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.0.get(&path.to_ascii_lowercase()).cloned()
    }
}

/// The decoded sounds.
pub struct SoundLibrary {
    source: Box<dyn SoundSource>,
    cache: BTreeMap<String, Option<Arc<Sound>>>,
    order: VecDeque<String>,
    bytes: usize,
    budget: usize,
    /// Files that could not be read or decoded.
    pub failures: Vec<String>,
    /// Files decoded.
    pub decoded: u32,
}

impl SoundLibrary {
    pub fn new(source: Box<dyn SoundSource>, budget: usize) -> Self {
        SoundLibrary {
            source,
            cache: BTreeMap::new(),
            order: VecDeque::new(),
            bytes: 0,
            budget: budget.max(MIN_CACHE_BYTES),
            failures: Vec::new(),
            decoded: 0,
        }
    }

    pub fn exists(&self, path: &str) -> bool {
        self.source.exists(path)
    }

    /// The decoded file, from the cache or read and decoded now.
    pub fn get(&mut self, path: &str) -> Option<Arc<Sound>> {
        if path.is_empty() {
            return None;
        }
        let key = path.to_ascii_lowercase();
        if let Some(found) = self.cache.get(&key) {
            return found.clone();
        }
        let sound = self
            .source
            .read(path)
            .ok_or_else(|| "not found".to_owned())
            .and_then(|bytes| decode(bytes, &extension_of(path)))
            .map(Arc::new);
        let sound = match sound {
            Ok(s) => {
                self.decoded += 1;
                Some(s)
            }
            Err(e) => {
                self.failures.push(format!("{path}: {e}"));
                None
            }
        };
        if let Some(s) = &sound {
            self.bytes += s.byte_size();
            self.order.push_back(key.clone());
        }
        self.cache.insert(key, sound.clone());
        while self.bytes > self.budget {
            let Some(old) = self.order.pop_front() else {
                break;
            };
            if let Some(Some(s)) = self.cache.remove(&old) {
                self.bytes = self.bytes.saturating_sub(s.byte_size());
            }
        }
        sound
    }

    /// `getFileLengthMS`.
    pub fn length_ms(&mut self, path: &str) -> f32 {
        self.get(path).map_or(0.0, |s| s.duration_ms())
    }

    pub fn cached_bytes(&self) -> usize {
        self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::wav_pcm16;

    #[test]
    fn a_file_is_decoded_once_and_a_missing_one_is_remembered() {
        let mut files = MemorySource::default();
        files
            .0
            .insert("data\\a.wav".into(), wav_pcm16(8000, 1, &[100; 800]));
        let mut lib = SoundLibrary::new(Box::new(files), 0);
        let a = lib.get("Data\\A.wav").unwrap();
        let b = lib.get("data\\a.wav").unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        assert_eq!(lib.decoded, 1);
        assert!((lib.length_ms("data\\a.wav") - 100.0).abs() < 0.01);
        assert!(lib.get("data\\missing.wav").is_none());
        assert!(lib.get("data\\missing.wav").is_none());
        assert_eq!(lib.failures.len(), 1);
    }

    #[test]
    fn the_oldest_buffers_go_first_over_the_budget() {
        let mut files = MemorySource::default();
        for n in 0..3 {
            files
                .0
                .insert(format!("{n}.wav"), wav_pcm16(8000, 1, &[100; 1000]));
        }
        let mut lib = SoundLibrary::new(Box::new(files), 0);
        lib.budget = 8000;
        lib.get("0.wav");
        lib.get("1.wav");
        lib.get("2.wav");
        assert!(lib.cached_bytes() <= 8000);
        assert_eq!(lib.cache.len(), 2);
        assert!(!lib.cache.contains_key("0.wav"));
    }
}
