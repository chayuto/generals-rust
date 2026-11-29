//! The parts of `CHUNK_GameLogic` that are written so far (`GameLogic::xfer`, packet
//! `PKT-440`; golden test `crates/zh_logic/tests/golden_save_game.rs`).
//!
//! The block holds a header (version, frame, object table of contents and object
//! count), each object behind its table id, and a tail. The objects are written by
//! `save_object`, but some module blocks differ and the tail is not written, so the
//! block is not part of the file and each part is written on its own.

use zh_common::types::{UnsignedInt, UnsignedShort, XferVersion};
use zh_common::xfer::{Xfer, XferError};

use crate::sim::{SimApi, SimContext};

/// `GameLogic::xfer`'s `currentVersion`.
const VERSION: XferVersion = if cfg!(feature = "retail-xfer-save") {
    10
} else {
    11
};

/// The template names of the objects, in the order of the logic's object list.
fn object_names(sim: &SimContext) -> Result<Vec<String>, XferError> {
    sim.world
        .objects
        .world_iter()
        .map(|slot| {
            sim.object_template_id(slot)
                .and_then(|id| {
                    sim.rules
                        .thing_factory
                        .find_by_template_id_final(id.0 as u16)
                })
                .map(|t| t.get_name().to_owned())
                .ok_or(XferError::InvalidData)
        })
        .collect()
}

/// Saves what comes before the first object.
pub fn save_logic_header(sim: &SimContext, xfer: &mut dyn Xfer) -> Result<(), XferError> {
    let mut version = VERSION;
    xfer.xfer_version(&mut version, VERSION)?;
    let mut frame: UnsignedInt = sim.world.frame;
    xfer.xfer_unsigned_int(&mut frame)?;

    // `xferObjectTOC`: an id per template, in the order the list first has them.
    let names = object_names(sim)?;
    let mut contents: Vec<&String> = Vec::new();
    for name in &names {
        if !contents.contains(&name) {
            contents.push(name);
        }
    }
    let mut version: XferVersion = 1;
    xfer.xfer_version(&mut version, 1)?;
    let mut count = contents.len() as UnsignedInt;
    xfer.xfer_unsigned_int(&mut count)?;
    for (index, name) in contents.into_iter().enumerate() {
        let mut name = name.clone();
        xfer.xfer_ascii_string(&mut name)?;
        let mut id = (index + 1) as UnsignedShort;
        xfer.xfer_unsigned_short(&mut id)?;
    }

    let mut objects = names.len() as UnsignedInt;
    xfer.xfer_unsigned_int(&mut objects)
}
