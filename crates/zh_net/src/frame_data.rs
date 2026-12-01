//! `FrameData.cpp` and `FrameDataManager.cpp`: the commands of one player for each frame, and
//! whether all of them have arrived.
//!
//! Packet: slice N2 of docs/CLIENT_ARCHITECTURE_PLAN.md. Tests:
//! `crates/zh_net/tests/lockstep_sim.rs` and `crates/zh_net/tests/golden_net_frames.rs`.

use crate::command_list::NetCommandList;
use crate::command_msg::NetCommandMsg;
use crate::config::NetConfig;

/// `FrameDataReturnType`. The numbers are the reference's: the connection manager tests the value
/// for zero.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameDataReturnType {
    NotReady = 0,
    Resend = 1,
    Ready = 2,
}

/// `FrameData`: one player's commands for one frame.
#[derive(Debug, Clone)]
pub struct FrameData {
    frame: u32,
    command_list: NetCommandList,
    command_count: u32,
    /// How many commands the player says the frame has; -1 (all ones) until its `FrameInfo` is in.
    frame_command_count: u32,
}

impl Default for FrameData {
    fn default() -> Self {
        FrameData::new()
    }
}

impl FrameData {
    /// The constructor.
    pub fn new() -> FrameData {
        FrameData {
            frame: 0,
            command_list: NetCommandList::new(),
            command_count: 0,
            frame_command_count: u32::MAX,
        }
    }

    /// `init` / `reset`.
    pub fn init(&mut self) {
        self.frame = 0;
        self.command_list.reset();
        self.frame_command_count = u32::MAX;
        self.command_count = 0;
    }

    pub fn reset(&mut self) {
        self.init();
    }

    pub fn frame(&self) -> u32 {
        self.frame
    }

    pub fn set_frame(&mut self, frame: u32) {
        self.frame = frame;
    }

    /// `allCommandsReady`: ready when the count the player announced equals the commands held.
    /// More commands than announced clears the frame and asks for a resend.
    pub fn all_commands_ready(&mut self) -> FrameDataReturnType {
        if self.frame_command_count == self.command_count {
            return FrameDataReturnType::Ready;
        }
        if self.command_count > self.frame_command_count {
            self.reset();
            return FrameDataReturnType::Resend;
        }
        FrameDataReturnType::NotReady
    }

    pub fn set_frame_command_count(&mut self, frame_command_count: u32) {
        self.frame_command_count = frame_command_count;
    }

    pub fn frame_command_count(&self) -> u32 {
        self.frame_command_count
    }

    pub fn command_count(&self) -> u32 {
        self.command_count
    }

    /// `addCommand`: a command already held is not added again.
    pub fn add_command(&mut self, msg: &NetCommandMsg) {
        if self.command_list.find_message(msg).is_some() {
            return;
        }
        self.command_list.add_message(msg, 0);
        self.command_count += 1;
    }

    pub fn command_list(&self) -> &NetCommandList {
        &self.command_list
    }

    /// `zeroFrame`: the frame has no commands and says so.
    pub fn zero_frame(&mut self) {
        self.command_count = 0;
        self.frame_command_count = 0;
    }

    /// `destroyGameMessages`.
    pub fn destroy_game_messages(&mut self) {
        self.command_list.reset();
        self.command_count = 0;
    }
}

/// `FrameDataManager`: the ring of [`FrameData`] for one player. For the local player the frame
/// command count follows the commands added, as the player is always complete.
#[derive(Debug, Clone)]
pub struct FrameDataManager {
    is_local: bool,
    frame_data: Vec<FrameData>,
    is_quitting: bool,
    quit_frame: u32,
    max_frames_ahead: u32,
}

impl FrameDataManager {
    pub fn new(is_local: bool, cfg: &NetConfig) -> FrameDataManager {
        FrameDataManager {
            is_local,
            frame_data: vec![FrameData::new(); cfg.frame_data_length() as usize],
            is_quitting: false,
            quit_frame: 0,
            max_frames_ahead: cfg.max_frames_ahead as u32,
        }
    }

    fn index(&self, frame: u32) -> usize {
        (frame % self.frame_data.len() as u32) as usize
    }

    /// `init`.
    pub fn init(&mut self) {
        let local = self.is_local;
        for fd in self.frame_data.iter_mut() {
            fd.init();
            if local {
                fd.set_frame_command_count(fd.command_count());
            }
        }
        self.is_quitting = false;
        self.quit_frame = 0;
    }

    pub fn reset(&mut self) {
        self.init();
    }

    /// `addNetCommandMsg`: files the command under its execution frame.
    pub fn add_net_command_msg(&mut self, msg: &NetCommandMsg) {
        let i = self.index(msg.execution_frame);
        self.frame_data[i].add_command(msg);
        if self.is_local {
            let n = self.frame_data[i].command_count();
            self.frame_data[i].set_frame_command_count(n);
        }
    }

    pub fn all_commands_ready(&mut self, frame: u32) -> FrameDataReturnType {
        let i = self.index(frame);
        self.frame_data[i].all_commands_ready()
    }

    pub fn frame_command_list(&self, frame: u32) -> &NetCommandList {
        &self.frame_data[self.index(frame)].command_list
    }

    /// `resetFrame`; `is_advancing` defaults to true in the reference.
    pub fn reset_frame(&mut self, frame: u32, is_advancing: bool) {
        let i = self.index(frame);
        self.frame_data[i].reset();
        if is_advancing {
            self.frame_data[i].set_frame(frame.wrapping_add(self.max_frames_ahead));
        }
        if self.is_local {
            let n = self.frame_data[i].command_count();
            self.frame_data[i].set_frame_command_count(n);
        }
    }

    pub fn command_count(&self, frame: u32) -> u32 {
        self.frame_data[self.index(frame)].command_count()
    }

    pub fn set_frame_command_count(&mut self, frame: u32, command_count: u32) {
        let i = self.index(frame);
        self.frame_data[i].set_frame_command_count(command_count);
    }

    pub fn frame_command_count(&self, frame: u32) -> u32 {
        self.frame_data[self.index(frame)].frame_command_count()
    }

    /// `zeroFrames`.
    pub fn zero_frames(&mut self, starting_frame: u32, num_frames: u32) {
        let len = self.frame_data.len() as u32;
        let mut index = starting_frame % len;
        for _ in 0..num_frames {
            self.frame_data[index as usize].zero_frame();
            index = (index + 1) % len;
        }
    }

    /// `destroyGameMessages`.
    pub fn destroy_game_messages(&mut self) {
        for fd in self.frame_data.iter_mut() {
            fd.destroy_game_messages();
        }
    }

    /// `setQuitFrame`: also sets the quitting flag.
    pub fn set_quit_frame(&mut self, frame: u32) {
        self.is_quitting = true;
        self.quit_frame = frame;
    }

    pub fn quit_frame(&self) -> u32 {
        self.quit_frame
    }

    pub fn is_quitting(&self) -> bool {
        self.is_quitting
    }
}
