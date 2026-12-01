//! `NetCommandList.cpp` and `NetCommandWrapperList.cpp`.
//!
//! [`NetCommandList`] keeps commands ordered by type, then player, then command id, and drops a
//! command it already holds. [`NetCommandWrapperList`] collects the fragments of oversize
//! commands and gives the command back when every fragment has arrived.

use crate::command_msg::{NetCommandBody, NetCommandMsg, NetCommandRef};
use crate::defs::{is_command_id_newer, NetCommandType, WireFormat, MAX_PACKET_SIZE};
use crate::packet::construct_net_command_msg_from_raw_data;

fn is_command_newer(new_command: &NetCommandMsg, old_command: &NetCommandMsg) -> bool {
    if new_command.command_type() != old_command.command_type() {
        return new_command.command_type() > old_command.command_type();
    }
    if new_command.player_id != old_command.player_id {
        return new_command.player_id > old_command.player_id;
    }
    is_command_id_newer(
        new_command.sort_number() as u16,
        old_command.sort_number() as u16,
    )
}

fn is_command_from_same_player_group(first: &NetCommandMsg, second: &NetCommandMsg) -> bool {
    first.command_type() == second.command_type() && first.player_id == second.player_id
}

fn is_command_newer_in_same_player_group(
    new_command: &NetCommandMsg,
    old_command: &NetCommandMsg,
) -> bool {
    is_command_from_same_player_group(new_command, old_command)
        && is_command_id_newer(
            new_command.sort_number() as u16,
            old_command.sort_number() as u16,
        )
}

/// `NetCommandList::isEqualCommandMsg`.
pub fn is_equal_command_msg(msg1: &NetCommandMsg, msg2: &NetCommandMsg) -> bool {
    let (t1, t2) = (msg1.command_type(), msg2.command_type());
    if t1.requires_command_id() != t2.requires_command_id() {
        return false;
    }
    if t1.requires_command_id() {
        return msg1.player_id == msg2.player_id && msg1.id == msg2.id;
    }
    if t1 != t2 || msg1.player_id != msg2.player_id {
        return false;
    }
    match (&msg1.body, &msg2.body) {
        (NetCommandBody::AckStage1(a), NetCommandBody::AckStage1(b))
        | (NetCommandBody::AckStage2(a), NetCommandBody::AckStage2(b))
        | (NetCommandBody::AckBoth(a), NetCommandBody::AckBoth(b)) => {
            a.original_player_id == b.original_player_id && a.command_id == b.command_id
        }
        _ => false,
    }
}

/// `NetCommandList`, the reference's doubly linked list as a vector. `last_inserted` is the
/// `m_lastMessageInserted` hint (an index) that makes in-order insertion cheap.
#[derive(Debug, Clone, Default)]
pub struct NetCommandList {
    items: Vec<NetCommandRef>,
    last_inserted: Option<usize>,
}

impl NetCommandList {
    pub fn new() -> NetCommandList {
        NetCommandList::default()
    }

    /// `init` / `reset`.
    pub fn reset(&mut self) {
        self.items.clear();
        self.last_inserted = None;
    }

    pub fn length(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&NetCommandRef> {
        self.items.get(index)
    }

    pub fn get_mut(&mut self, index: usize) -> Option<&mut NetCommandRef> {
        self.items.get_mut(index)
    }

    pub fn iter(&self) -> std::slice::Iter<'_, NetCommandRef> {
        self.items.iter()
    }

    /// `getFirstMessage`.
    pub fn first_message(&self) -> Option<&NetCommandRef> {
        self.items.first()
    }

    /// `appendList`: adds every command of `other`, keeping its relay.
    pub fn append_list(&mut self, other: &NetCommandList) {
        for r in &other.items {
            self.add_message(&r.command, r.relay);
        }
    }

    /// `removeMessage`.
    pub fn remove_message(&mut self, index: usize) -> Option<NetCommandRef> {
        if index >= self.items.len() {
            return None;
        }
        if self.last_inserted == Some(index) {
            self.last_inserted = if index + 1 < self.items.len() {
                Some(index)
            } else {
                None
            };
        } else if let Some(li) = self.last_inserted {
            if li > index {
                self.last_inserted = Some(li - 1);
            }
        }
        Some(self.items.remove(index))
    }

    fn insert_at(&mut self, index: usize, msg: NetCommandRef) -> usize {
        self.items.insert(index, msg);
        self.last_inserted = Some(index);
        index
    }

    /// `addMessage`: inserts the command in order and returns its index, or `None` if the list
    /// already holds that command. `relay` is what the caller sets on the returned reference.
    pub fn add_message(&mut self, cmd: &NetCommandMsg, relay: u8) -> Option<usize> {
        let msg = NetCommandRef::with_relay(cmd.clone(), relay);
        if self.items.is_empty() {
            return Some(self.insert_at(0, msg));
        }
        if let Some(li) = self.last_inserted {
            let next = if li + 1 < self.items.len() {
                Some(li + 1)
            } else {
                None
            };
            let mut can_insert_after_last =
                is_command_newer_in_same_player_group(&msg.command, &self.items[li].command);
            if can_insert_after_last {
                if let Some(n) = next {
                    can_insert_after_last = is_command_newer(&self.items[n].command, &msg.command);
                }
            }
            if can_insert_after_last {
                if is_equal_command_msg(&self.items[li].command, &msg.command) {
                    return None;
                }
                return Some(self.insert_at(li + 1, msg));
            }
        }
        let len = self.items.len();
        let mtype = msg.command.command_type();
        if mtype > self.items[len - 1].command.command_type() {
            if is_equal_command_msg(&self.items[len - 1].command, &msg.command) {
                return None;
            }
            return Some(self.insert_at(len, msg));
        }
        if mtype < self.items[0].command.command_type() {
            if is_equal_command_msg(&self.items[0].command, &msg.command) {
                return None;
            }
            return Some(self.insert_at(0, msg));
        }
        let mut t = 0usize;
        while t < len && mtype > self.items[t].command.command_type() {
            t += 1;
        }
        if t == len {
            return self.append_unless_equal(msg);
        }
        while t < len
            && mtype == self.items[t].command.command_type()
            && msg.command.player_id > self.items[t].command.player_id
        {
            t += 1;
        }
        if t == len {
            return self.append_unless_equal(msg);
        }
        while t < len && is_command_newer_in_same_player_group(&msg.command, &self.items[t].command)
        {
            t += 1;
        }
        if t == len {
            return self.append_unless_equal(msg);
        }
        if t == 0 {
            if is_equal_command_msg(&self.items[0].command, &msg.command) {
                return None;
            }
            return Some(self.insert_at(0, msg));
        }
        if is_equal_command_msg(&self.items[t].command, &msg.command) {
            return None;
        }
        Some(self.insert_at(t, msg))
    }

    fn append_unless_equal(&mut self, msg: NetCommandRef) -> Option<usize> {
        let len = self.items.len();
        if is_equal_command_msg(&self.items[len - 1].command, &msg.command) {
            return None;
        }
        Some(self.insert_at(len, msg))
    }

    /// `findMessage`: the command equal to `msg`.
    pub fn find_message(&self, msg: &NetCommandMsg) -> Option<usize> {
        self.items
            .iter()
            .position(|r| is_equal_command_msg(&r.command, msg))
    }

    /// `findMessage(commandID, playerID)`.
    pub fn find_message_by_id(&self, command_id: u16, player_id: u8) -> Option<usize> {
        self.items.iter().position(|r| {
            r.command.command_type().requires_command_id()
                && r.command.id == command_id
                && r.command.player_id == player_id
        })
    }
}

/// A wrapped command under assembly (`NetCommandWrapperListNode`).
#[derive(Debug, Clone)]
struct WrapperNode {
    command_id: u16,
    data: Vec<u8>,
    total_data_length: u32,
    chunks_present: Vec<bool>,
    num_chunks_present: u32,
}

/// The most bytes one wrapped command may announce. The reference allocates whatever the wire
/// says; a peer must not make us allocate gigabytes.
const MAX_WRAPPED_COMMAND_BYTES: u32 = 16 * 1024 * 1024;

impl WrapperNode {
    fn is_complete(&self) -> bool {
        self.num_chunks_present as usize == self.chunks_present.len()
    }

    fn percent_complete(&self) -> i32 {
        if self.is_complete() {
            return 100;
        }
        let pct =
            (self.num_chunks_present as f32 / self.chunks_present.len() as f32 * 100.0f32) as i32;
        pct.min(99)
    }

    /// `copyChunkData`.
    fn copy_chunk_data(&mut self, w: &crate::command_msg::NetWrapperCommand) {
        let chunk_number = w.chunk_number as usize;
        if chunk_number >= self.chunks_present.len() {
            return;
        }
        if self.chunks_present[chunk_number] {
            return;
        }
        let offset = w.data_offset as u64;
        let length = w.data.len() as u64;
        if offset >= self.total_data_length as u64 {
            return;
        }
        if length > MAX_PACKET_SIZE as u64 {
            return;
        }
        if offset + length > self.total_data_length as u64 {
            return;
        }
        self.data[offset as usize..(offset + length) as usize].copy_from_slice(&w.data);
        self.chunks_present[chunk_number] = true;
        self.num_chunks_present += 1;
    }
}

/// `NetCommandWrapperList`: the wrapped commands being assembled, newest first.
#[derive(Debug, Clone, Default)]
pub struct NetCommandWrapperList {
    list: Vec<WrapperNode>,
}

impl NetCommandWrapperList {
    pub fn new() -> NetCommandWrapperList {
        NetCommandWrapperList::default()
    }

    pub fn reset(&mut self) {
        self.list.clear();
    }

    /// `getPercentComplete`.
    pub fn percent_complete(&self, wrapped_command_id: u16) -> i32 {
        self.list
            .iter()
            .find(|n| n.command_id == wrapped_command_id)
            .map_or(0, |n| n.percent_complete())
    }

    /// `processWrapper`: files a fragment under its wrapped command.
    pub fn process_wrapper(&mut self, r: &NetCommandRef) {
        let NetCommandBody::Wrapper(w) = &r.command.body else {
            return;
        };
        let idx = match self
            .list
            .iter()
            .position(|n| n.command_id == w.wrapped_command_id)
        {
            Some(i) => i,
            None => {
                // A wrapper that announces nothing, or too much, cannot be assembled.
                if w.num_chunks == 0
                    || w.total_data_length > MAX_WRAPPED_COMMAND_BYTES
                    || w.num_chunks > MAX_WRAPPED_COMMAND_BYTES
                {
                    return;
                }
                self.list.insert(
                    0,
                    WrapperNode {
                        command_id: w.wrapped_command_id,
                        data: vec![0u8; w.total_data_length as usize],
                        total_data_length: w.total_data_length,
                        chunks_present: vec![false; w.num_chunks as usize],
                        num_chunks_present: 0,
                    },
                );
                0
            }
        };
        self.list[idx].copy_chunk_data(w);
    }

    /// `getReadyCommands`: the commands whose fragments are all here, in a new list. They leave
    /// this list.
    pub fn get_ready_commands(&mut self, fmt: WireFormat) -> NetCommandList {
        let mut ret = NetCommandList::new();
        let mut i = 0;
        while i < self.list.len() {
            if self.list[i].is_complete() {
                let node = self.list.remove(i);
                // The reference passes the length as an `UnsignedShort`.
                if let Ok(Some(r)) = construct_net_command_msg_from_raw_data(
                    &node.data,
                    node.total_data_length as u16,
                    fmt,
                ) {
                    ret.add_message(&r.command, r.relay);
                }
            } else {
                i += 1;
            }
        }
        ret
    }
}

/// Whether `t` can be carried in a wrapper (`ConstructBigCommandList` refuses the others).
pub fn can_be_wrapped(t: NetCommandType) -> bool {
    t.requires_command_id()
}
