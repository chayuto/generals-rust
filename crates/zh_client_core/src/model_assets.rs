//! The render objects of the W3D files, found by name as `W3DAssetManager` does:
//! `Create_Render_Obj` loads `<part before '.'>.w3d` when no prototype has the name,
//! and the first prototype of a name stays (`Load_3D_Assets`). Meshes are held as
//! [`PreparedMesh`]; an HLod lists its sub-objects by name and bone.
//!
//! Golden test: `tests/golden_model_mesh_retail.rs` (HLod layout and prepared meshes
//! of every model a template's default state uses).

use std::collections::BTreeMap;
use std::sync::Arc;

use zh_assets::w3d::anim::{Animation, Hierarchy};
use zh_assets::w3d::objects::HLod;
use zh_assets::w3d::{self, Object};

use crate::mesh_prep::{prepare, PreparedMesh};
use crate::w3d_emitter::EmitterDef;

/// `RenderObjClass::Class_ID` of the kinds a model holds.
pub const CLASSID_MESH: i32 = 0;
pub const CLASSID_PARTICLEEMITTER: i32 = 15;
pub const CLASSID_NULL: i32 = 22;
pub const CLASSID_HLOD: i32 = 25;
pub const CLASSID_AABOX: i32 = 26;
pub const CLASSID_OBBOX: i32 = 27;

/// A render object that is not an HLod.
#[derive(Clone)]
pub enum Plain {
    Mesh(Arc<PreparedMesh>),
    /// A particle emitter with something to emit; its class is [`CLASSID_PARTICLEEMITTER`].
    Emitter(Arc<EmitterDef>),
    /// A collision box, an emitter with nothing to emit or a null object: only its class is kept.
    Other(i32),
}

impl Plain {
    pub fn class_id(&self) -> i32 {
        match self {
            Plain::Mesh(_) => CLASSID_MESH,
            Plain::Emitter(_) => CLASSID_PARTICLEEMITTER,
            Plain::Other(c) => *c,
        }
    }
}

type Reader = Box<dyn FnMut(&str) -> Option<Vec<u8>>>;

pub struct ModelAssets {
    read: Reader,
    files: BTreeMap<String, ()>,
    plain: BTreeMap<String, Plain>,
    hlods: BTreeMap<String, HLod>,
    hierarchies: BTreeMap<String, Hierarchy>,
    animations: BTreeMap<String, Arc<Animation>>,
}

impl ModelAssets {
    /// `read` returns the bytes of a file by its archive path.
    pub fn new(read: impl FnMut(&str) -> Option<Vec<u8>> + 'static) -> Self {
        Self {
            read: Box::new(read),
            files: BTreeMap::new(),
            plain: BTreeMap::new(),
            hlods: BTreeMap::new(),
            hierarchies: BTreeMap::new(),
            animations: BTreeMap::new(),
        }
    }

    /// `Load_3D_Assets` of `<stem>.w3d`, once.
    fn load_file(&mut self, stem: &str) {
        if self.files.insert(stem.to_owned(), ()).is_some() {
            return;
        }
        // The installed language's directory comes before `W3D_DIR_PATH`.
        let Some(bytes) = (self.read)(&format!("Data\\English\\Art\\W3D\\{stem}.w3d"))
            .or_else(|| (self.read)(&format!("Art\\W3D\\{stem}.w3d")))
        else {
            return;
        };
        let lower = str::to_ascii_lowercase;
        for object in w3d::parse(&bytes).objects {
            match object {
                Object::Mesh(mesh) => {
                    let name = lower(&mesh.name());
                    let prepared = Plain::Mesh(Arc::new(prepare(&mesh)));
                    self.plain.entry(name).or_insert(prepared);
                }
                Object::Box(b) => {
                    let class = if b.attributes & 1 != 0 {
                        CLASSID_OBBOX
                    } else {
                        CLASSID_AABOX
                    };
                    self.plain
                        .entry(lower(&b.name))
                        .or_insert(Plain::Other(class));
                }
                Object::Emitter(e) => {
                    let plain = EmitterDef::from_w3d(&e).map_or(
                        Plain::Other(CLASSID_PARTICLEEMITTER),
                        |def| Plain::Emitter(Arc::new(def)),
                    );
                    self.plain.entry(lower(&e.name)).or_insert(plain);
                }
                Object::HLod(hlod) => {
                    self.hlods.entry(lower(&hlod.name)).or_insert(hlod);
                }
                Object::Hierarchy(tree) => {
                    self.hierarchies.entry(lower(&tree.name)).or_insert(tree);
                }
                Object::Animation(anim) => {
                    let name = format!("{}.{}", anim.hierarchy_name, anim.name);
                    self.animations.entry(lower(&name)).or_insert(Arc::new(anim));
                }
            }
        }
    }

    /// `Create_Render_Obj`'s load on demand, by lower-case name.
    pub fn demand(&mut self, name: &str) {
        if !self.plain.contains_key(name) && !self.hlods.contains_key(name) {
            self.load_file(name.split('.').next().unwrap_or(name));
        }
    }

    pub fn hlod(&mut self, name: &str) -> Option<&HLod> {
        self.demand(name);
        self.hlods.get(name)
    }

    /// A render object that is no HLod: a mesh, a box, an emitter.
    pub fn plain(&mut self, name: &str) -> Option<&Plain> {
        self.demand(name);
        self.plain.get(name)
    }

    /// A sub-object by name: a plain object, or `None` for another HLod or a file that
    /// is not there. (The reference makes a `NULL` object for the name `NULL`.)
    pub fn sub_object(&mut self, name: &str) -> Option<Plain> {
        if name == "null" {
            return Some(Plain::Other(CLASSID_NULL));
        }
        self.plain(name).cloned()
    }

    /// The hierarchy of a name, from `<name>.w3d` when not read yet.
    pub fn skeleton(&mut self, name: &str) -> Option<&Hierarchy> {
        if !self.hierarchies.contains_key(name) {
            self.load_file(name);
        }
        self.hierarchies.get(name)
    }

    /// `Get_HAnim`: an animation comes from the file named after its second part.
    pub fn animation(&mut self, name: &str) -> Option<Arc<Animation>> {
        if !self.animations.contains_key(name) {
            self.load_file(name.split_once('.')?.1);
        }
        self.animations.get(name).cloned()
    }
}
