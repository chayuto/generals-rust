//! The file transfer of `ConnectionManager.cpp` (`sendFileAnnounce`, `sendFile`, `processFile`,
//! `processFileAnnounce`, `processFileProgress`, and the progress that `processWrapper` reports):
//! how the host gets a map to the players that lack it. The reference's `FileTransfer.cpp` is
//! the lobby side of this and belongs with the LAN lobby.
//!
//! The flow: the sender announces the file to every other player (`NetFileAnnounceCommandMsg`:
//! the portable file name, the players that need it, and a file id taken from the command id
//! counter) and sets those players' progress to 0; the others to 100. It then sends the file
//! (`NetFileCommandMsg`, carrying that id as its command id), which the connection layer cuts into
//! wrapper commands when it does not fit a packet. A receiver reports its share of the wrappers
//! as `NetFileProgressCommandMsg` each time it grows, and 100 once the file is in. Everybody keeps
//! the progress of every player per file; it only goes up.
//!
//! The file system is the owner's: a file that arrives and passes the checks is handed over as a
//! [`ReceivedFile`] to write, and the name a message carries is a portable one, mapped to a real
//! one by [`portable_to_real`] (the reference's `TheGameState->portableMapPathToRealMapPath`) or by
//! the owner's [`PathMapper`].
//!
//! The checks are those of `ConnectionManager.cpp`: a name that points outside the target
//! directory is refused, only six extensions are taken, each with a size limit, an `.ini` may not
//! hold a NUL and a `.tga` must be a TGA 2 file.
//!
//! Packet: slice N4 of docs/CLIENT_ARCHITECTURE_PLAN.md. Tests:
//! `crates/zh_net/tests/file_transfer_sim.rs`.

use std::collections::BTreeMap;

use crate::connection_manager::SLOTS;

/// A file that arrived whole and passed the checks, for the owner to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceivedFile {
    pub from_player: u8,
    pub file_id: u16,
    /// The real name, as the path mapper made it.
    pub real_name: String,
    pub data: Vec<u8>,
}

/// Maps a portable file name to the name to write; `None` for a name that is not acceptable.
pub type PathMapper = Box<dyn Fn(&str) -> Option<String>>;

/// `portableMapPathToRealMapPath`, for a name that stays inside the target directory: relative,
/// without `..` and without a drive; backslashes become slashes.
pub fn portable_to_real(portable: &str) -> Option<String> {
    let name = portable.replace('\\', "/");
    if name.is_empty()
        || name.starts_with('/')
        || name.contains(':')
        || name.split('/').any(|part| part == ".." || part.is_empty())
    {
        return None;
    }
    Some(name)
}

/// `hasValidTransferFileExtension`.
pub fn has_valid_transfer_file_extension(path: &str) -> bool {
    match path.rsplit_once('.') {
        Some((_, ext)) if !ext.is_empty() => ["map", "ini", "str", "wak", "tga", "txt"]
            .iter()
            .any(|e| e.eq_ignore_ascii_case(ext)),
        _ => false,
    }
}

/// `hasValidTransferFileContent`: the size limit of the extension and its content check.
pub fn has_valid_transfer_file_content(path: &str, data: &[u8]) -> bool {
    let Some((_, ext)) = path.rsplit_once('.') else {
        return false;
    };
    let ext = ext.to_ascii_lowercase();
    let max: usize = match ext.as_str() {
        "map" => 5 * 1024 * 1024,
        "ini" => 2 * 1024 * 1024,
        "str" => 512 * 1024,
        "txt" => 1024 * 1024,
        "tga" => 2 * 1024 * 1024,
        "wak" => 128 * 1024,
        _ => return false,
    };
    if data.len() > max {
        return false;
    }
    match ext.as_str() {
        "ini" => !data.contains(&0),
        "tga" => {
            // TGAHeader (18 bytes) and TGA2Footer (26 bytes: two offsets, the 16 byte
            // signature, '.' and NUL).
            if data.len() < 18 + 26 {
                return false;
            }
            let f = &data[data.len() - 26..];
            &f[8..24] == b"TRUEVISION-XFILE" && f[24] == b'.' && f[25] == 0
        }
        _ => true,
    }
}

/// The static maps of `ConnectionManager.cpp`, per session.
#[derive(Default)]
pub struct FileTransfer {
    /// `s_fileCommandMap`: the real name by file id.
    commands: BTreeMap<u16, String>,
    /// `s_fileRecipientMaskMap`.
    recipient_masks: BTreeMap<u16, u8>,
    /// `s_fileProgressMap`: per player, per file id, 0 to 100.
    progress: [BTreeMap<u16, i32>; SLOTS],
    received: Vec<ReceivedFile>,
}

impl FileTransfer {
    pub fn new() -> FileTransfer {
        FileTransfer::default()
    }

    /// The constructor's and destructor's clearing.
    pub fn clear(&mut self) {
        self.commands.clear();
        self.recipient_masks.clear();
        for p in self.progress.iter_mut() {
            p.clear();
        }
    }

    /// `processFileAnnounce`: the file is expected; players that do not need it are done.
    pub fn process_announce(&mut self, file_id: u16, real_name: String, player_mask: u8) {
        self.commands.insert(file_id, real_name);
        self.recipient_masks.insert(file_id, player_mask);
        for i in 0..SLOTS {
            let p = if (1u8 << i) & player_mask != 0 {
                0
            } else {
                100
            };
            self.progress[i].insert(file_id, p);
        }
    }

    /// `processFileProgress`: only ever up. A player out of range is ignored.
    pub fn process_progress(&mut self, player: u32, file_id: u16, progress: i32) {
        if player as usize >= SLOTS {
            return;
        }
        let old = self.progress[player as usize]
            .get(&file_id)
            .copied()
            .unwrap_or(0);
        self.progress[player as usize].insert(file_id, old.max(progress));
    }

    /// Whether `file_id` was announced.
    pub fn is_announced(&self, file_id: u16) -> bool {
        self.commands.contains_key(&file_id)
    }

    /// The progress `player` has made on a file id, 0 for one that was not announced.
    pub fn progress_of_id(&self, player: usize, file_id: u16) -> i32 {
        self.progress
            .get(player)
            .and_then(|m| m.get(&file_id))
            .copied()
            .unwrap_or(0)
    }

    /// `getFileTransferProgress`: the progress of the file at `path`, 0 when it was not
    /// announced.
    pub fn progress(&self, player: usize, path: &str) -> i32 {
        for (id, name) in &self.commands {
            if name == path {
                return self.progress_of_id(player, *id);
            }
        }
        0
    }

    pub(crate) fn push_received(&mut self, f: ReceivedFile) {
        self.received.push(f);
    }

    /// The files that arrived since the last call.
    pub fn take_received(&mut self) -> Vec<ReceivedFile> {
        std::mem::take(&mut self.received)
    }
}
