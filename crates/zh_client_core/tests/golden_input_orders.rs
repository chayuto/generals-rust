//! The selection translator of `zh_client_core::select_xlat` against the reference
//! (`docs/golden_vectors/InputOrders.json`, recorded by `tests/cpp_harness/gen_input_orders.cpp`):
//! 64 seeded scenarios of 24 frames of raw keys and mouse input, UI mode changes and injected
//! group messages run through `Keyboard`, `Mouse` and the chain `MetaEventTranslator` (20),
//! `SelectionTranslator` (50), `HintSpyTranslator` (100) over a scripted world of 16 objects
//! (see [`SPECS`]). One line per message of the chain and per frame of UI state is hashed. The
//! "World" lines are what the reference's real `Object` and `Drawable` answer for each object, so a
//! wrong entry in this file's table fails there first. The digests hold counts and hashes only.
//! The test needs the retail archives (`ZH_DIR`) for the `CommandMap` and skips cleanly without
//! them; `INPUT_ORDERS_DUMP=<file>` writes the lines for a diff against the oracle's `ORACLE_DUMP`.

mod common;

use std::collections::BTreeMap;

use common::{fnv, game_dir, FNV_BASIS};
use zh_client_core::input::*;
use zh_client_core::look_at::ViewHost;
use zh_client_core::select_xlat::*;
use zh_client_core::xlat::*;
use zh_common::golden_json::{get_str, get_u32};
use zh_common::io::file::OsDiskFileHost;
use zh_common::math::{Coord3D, ICoord2D, IRegion2D};
use zh_common::types::{DrawableId, Int, ObjectId, Relationship, UnsignedInt};
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};
use zh_logic::gamelogic::message_stream::{
    GameMessage, GameMessageArgumentDataType as Dt, GameMessageType as T,
};
use zh_logic::rules::command_button::GuiCommandType;
use zh_logic::rules::kind_of::KindOfType as K;

const VECTORS: &str = include_str!("../../../docs/golden_vectors/InputOrders.json");

struct Gen(u32);

impl Gen {
    fn new(s: u32) -> Self {
        Gen((0x9E37_79B9u32 ^ s.wrapping_mul(2_654_435_761)) | 1)
    }
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
}

#[derive(Default)]
struct Digest {
    n: u64,
    h: u64,
}

impl Digest {
    fn new() -> Self {
        Self { n: 0, h: FNV_BASIS }
    }
    fn add(&mut self, s: &str) {
        self.h = fnv(self.h, s.as_bytes());
        self.h = fnv(self.h, b"\n");
        self.n += 1;
    }
}

#[derive(Default)]
struct Out {
    cats: BTreeMap<String, Digest>,
    lines: Vec<String>,
}

impl Out {
    fn put(&mut self, cat: &str, line: String) {
        self.cats
            .entry(cat.to_string())
            .or_insert_with(Digest::new)
            .add(&line);
        self.lines.push(format!("{cat}|{line}"));
    }
}

// ------------------------------------------------------------------ the scripted world

struct Spec {
    tmpl: &'static str,
    team: char,
    x: i32,
    y: i32,
    /// 1 hidden drawable, 2 `OBJECT_STATUS_UNSELECTABLE`.
    flags: u32,
}

const fn spec(tmpl: &'static str, team: char, x: i32, y: i32, flags: u32) -> Spec {
    Spec {
        tmpl,
        team,
        x,
        y,
        flags,
    }
}

const SPECS: [Spec; 16] = [
    spec("XSoldier", 'A', 100, 100, 0),
    spec("XSoldier", 'A', 130, 100, 0),
    spec("XSoldier", 'A', 400, 300, 0),
    spec("XTank", 'A', 200, 200, 0),
    spec("XTank", 'A', 230, 210, 0),
    spec("XBarracks", 'A', 600, 100, 0),
    spec("XTank", 'B', 300, 400, 0),
    spec("XHut", 'B', 500, 450, 0),
    spec("XCivilian", 'N', 350, 150, 0),
    spec("XTree", 'N', 150, 450, 0),
    spec("XCrate", 'N', 700, 500, 0),
    spec("XSoldier", 'A', 100, 300, 1),
    spec("XSoldier", 'A', 150, 300, 2),
    spec("XGhost", 'A', 250, 50, 0),
    spec("XBunker", 'A', 500, 250, 0),
    spec("XSoldier", 'A', 420, 310, 0),
];

/// The `KindOf` list of the scripted templates (the INI of the reference).
fn template_kinds(tmpl: &str) -> Vec<K> {
    match tmpl {
        "XSoldier" | "XCivilian" => vec![K::Infantry, K::Selectable],
        "XTank" => vec![K::Vehicle, K::Selectable],
        "XBarracks" | "XHut" | "XBunker" => vec![K::Structure, K::Immobile, K::Selectable],
        "XTree" => vec![K::Shrubbery, K::Immobile],
        "XCrate" => vec![K::Crate, K::Selectable],
        "XGhost" => vec![K::Vehicle, K::ForceAttackable],
        _ => vec![],
    }
}

fn kind_mask(kinds: &[K]) -> KindMask {
    kinds.iter().fold(0, |m, k| m | kind_bit(*k))
}

/// Object and drawable ids are consecutive from these.
struct World {
    first_drawable: i32,
    first_object: i32,
    double_click_ms: u32,
}

impl World {
    fn drawable_id(&self, k: usize) -> DrawableId {
        DrawableId(self.first_drawable + k as i32)
    }
    fn object_id(&self, k: usize) -> ObjectId {
        ObjectId(self.first_object + k as i32)
    }
    fn index_of(&self, d: DrawableId) -> Option<usize> {
        let k = d.0 - self.first_drawable;
        (0..SPECS.len() as i32).contains(&k).then_some(k as usize)
    }
    fn kinds(k: usize) -> KindMask {
        kind_mask(&template_kinds(SPECS[k].tmpl))
    }
    fn is_mine(k: usize) -> bool {
        SPECS[k].team == 'A'
    }
    fn relationship(k: usize) -> Relationship {
        match SPECS[k].team {
            'A' => Relationship::Allies,
            'B' => Relationship::Enemies,
            _ => Relationship::Neutral,
        }
    }
    fn object_selectable(k: usize) -> bool {
        let kinds = Self::kinds(k);
        kinds & kind_bit(K::AlwaysSelectable) != 0
            || (kinds & kind_bit(K::Selectable) != 0 && SPECS[k].flags & 2 == 0)
    }
    fn mass_selectable(k: usize) -> bool {
        Self::object_selectable(k) && Self::kinds(k) & kind_bit(K::Structure) == 0
    }
    fn pos(k: usize) -> Coord3D {
        Coord3D::new(SPECS[k].x as f32, SPECS[k].y as f32, 0.0)
    }
    fn can_garrison(k: usize) -> bool {
        SPECS[k].tmpl == "XBunker"
    }
    fn context(k: usize) -> T {
        if Self::relationship(k) == Relationship::Enemies {
            T::MsgDoAttackObject
        } else if SPECS[k].tmpl == "XBarracks" {
            T::MsgEnter
        } else {
            T::MsgInvalid
        }
    }
    /// The creation order is the reverse of the client's drawable list.
    fn list_order() -> impl Iterator<Item = usize> {
        (0..SPECS.len()).rev()
    }
}

fn f(v: f32) -> String {
    format!("{:x}", v.to_bits())
}

struct Host {
    w: World,
    selected: Vec<usize>,
    force_attack: bool,
    prefer: bool,
    force_move: bool,
    gui: Option<GuiCommandView>,
    input_enabled: bool,
    quit: bool,
    prevent: bool,
    scrolling: bool,
    place: ObjectId,
    messages: i32,
    max_select: i32,
    displayed_max_warning: bool,
    alt_mouse: bool,
    cursor: i32,
    looks: i32,
    cam: Coord3D,
    lock: bool,
    ev: String,
}

impl Host {
    fn new(w: World) -> Self {
        Host {
            w,
            selected: Vec::new(),
            force_attack: false,
            prefer: false,
            force_move: false,
            gui: None,
            input_enabled: true,
            quit: false,
            prevent: false,
            scrolling: false,
            place: ObjectId::INVALID,
            messages: 0,
            max_select: 0,
            displayed_max_warning: false,
            alt_mouse: false,
            cursor: 0,
            looks: 0,
            cam: Coord3D::default(),
            lock: false,
            ev: String::new(),
        }
    }

    fn view(&self, k: usize) -> DrawableView {
        let kinds = World::kinds(k);
        DrawableView {
            id: self.w.drawable_id(k),
            object: Some(ObjectView {
                id: self.w.object_id(k),
                effectively_dead: false,
                unselectable_or_masked: SPECS[k].flags & 2 != 0,
                masked: false,
                selectable: World::object_selectable(k),
                mass_selectable: World::mass_selectable(k),
                locally_controlled: World::is_mine(k),
                relationship: World::relationship(k),
                contained: false,
            }),
            hidden: SPECS[k].flags & 1 != 0,
            obscured_by_shroud: false,
            position: World::pos(k),
            template: SPECS[k].tmpl.len() as u32 * 1000
                + SPECS[k].tmpl.bytes().map(u32::from).sum::<u32>(),
            kinds,
            selected: self.selected.contains(&k),
            selectable: World::object_selectable(k),
            mass_selectable: World::mass_selectable(k),
            open_container_drawable: None,
        }
    }

    fn message(&mut self) {
        self.messages += 1;
        self.ev += " msg";
    }

    fn select(&mut self, k: usize) {
        if !self.selected.contains(&k) {
            self.selected.insert(0, k);
        }
    }

    /// `InGameUI::selectMatchingAcrossRegion` over the objects of `candidates`.
    fn select_matching(&mut self, candidates: Vec<usize>) -> MatchingSelection {
        let mut templates: Vec<&str> = Vec::new();
        for &k in &self.selected {
            if World::is_mine(k) && !templates.contains(&SPECS[k].tmpl) {
                templates.push(SPECS[k].tmpl);
            }
        }
        if templates.is_empty() {
            return MatchingSelection {
                count: -1,
                new_objects: vec![],
            };
        }
        let mut count = 0;
        let mut new_objects = Vec::new();
        for t in templates {
            for &k in &candidates {
                if SPECS[k].tmpl == t
                    && World::is_mine(k)
                    && !self.selected.contains(&k)
                    && World::mass_selectable(k)
                {
                    if self.max_select > 0 && self.selected.len() as i32 >= self.max_select {
                        if !self.displayed_max_warning {
                            self.displayed_max_warning = true;
                            self.message();
                        }
                    } else {
                        self.select(k);
                        self.displayed_max_warning = false;
                        new_objects.push(self.w.object_id(k));
                        count += 1;
                    }
                }
            }
            self.displayed_max_warning = false;
        }
        MatchingSelection { count, new_objects }
    }

    fn in_region(&self, r: &IRegion2D) -> Vec<usize> {
        let pad = if r.hi.x == r.lo.x && r.hi.y == r.lo.y {
            12
        } else {
            0
        };
        World::list_order()
            .filter(|&k| {
                let (x, y) = (SPECS[k].x, SPECS[k].y);
                x >= r.lo.x - pad && x <= r.hi.x + pad && y >= r.lo.y - pad && y <= r.hi.y + pad
            })
            .collect()
    }
}

impl ViewHost for Host {
    fn time_ms(&self) -> UnsignedInt {
        1000
    }
    fn input_enabled(&self) -> bool {
        self.input_enabled
    }
    fn ui_is_scrolling(&self) -> bool {
        self.scrolling
    }
    fn set_ui_scrolling(&mut self, on: bool) {
        self.scrolling = on;
        self.ev += if on { " scroll1" } else { " scroll0" };
    }
    fn is_in_force_attack_mode(&self) -> bool {
        self.force_attack
    }
    fn use_alternate_mouse(&self) -> bool {
        self.alt_mouse
    }
    fn set_mouse_cursor(&mut self, c: Int) {
        self.cursor = c;
        self.ev += &format!(" cur{c}");
    }
    fn set_mouse_lock(&mut self, l: bool) {
        self.lock = l;
        self.ev += if l { " lock1" } else { " lock0" };
    }
}

impl SelectionHost for Host {
    fn ui_gui_command(&self) -> Option<GuiCommandView> {
        self.gui
    }
    fn ui_clear_gui_command(&mut self) {
        self.gui = None;
        self.ev += " clearGui";
    }
    fn ui_set_selecting(&mut self, on: bool) {
        self.ev += if on { " selecting1" } else { " selecting0" };
    }
    fn ui_end_area_select_hint_null(&mut self) {
        self.ev += " endnull";
    }
    fn ui_set_force_attack_mode(&mut self, on: bool) {
        self.force_attack = on;
    }
    fn ui_is_force_move_mode(&self) -> bool {
        self.force_move
    }
    fn ui_is_prefer_selection_mode(&self) -> bool {
        self.prefer
    }
    fn ui_selected_drawables(&self) -> Vec<DrawableId> {
        self.selected
            .iter()
            .map(|&k| self.w.drawable_id(k))
            .collect()
    }
    fn ui_select_drawable(&mut self, id: DrawableId) {
        if let Some(k) = self.w.index_of(id) {
            self.select(k);
        }
    }
    fn ui_deselect_drawable(&mut self, id: DrawableId) {
        if let Some(k) = self.w.index_of(id) {
            self.selected.retain(|&s| s != k);
        }
    }
    fn ui_deselect_all_drawables(&mut self) -> bool {
        let had = !self.selected.is_empty();
        self.selected.clear();
        had
    }
    fn ui_select_matching_across_screen(&mut self) -> MatchingSelection {
        let region = IRegion2D {
            lo: ICoord2D { x: 0, y: 0 },
            hi: ICoord2D { x: 800, y: 600 },
        };
        let m = self.select_matching(self.in_region(&region));
        if m.count == -1 || m.count > 0 {
            self.message();
        }
        m
    }
    fn ui_select_matching_across_map(&mut self) -> MatchingSelection {
        let m = self.select_matching(World::list_order().collect());
        if m.count == -1 || m.count > 0 {
            self.message();
        } else if self
            .selected
            .first()
            .map_or(true, |&k| World::kinds(k) & kind_bit(K::Structure) == 0)
        {
            self.message();
        }
        m
    }
    fn ui_max_select_count(&self) -> Int {
        self.max_select
    }
    fn ui_select_count(&self) -> Int {
        self.selected.len() as Int
    }
    fn ui_max_selection_message(&mut self, _max: Int) {
        self.message();
    }
    fn ui_is_quit_menu_visible(&self) -> bool {
        self.quit
    }
    fn ui_pending_place_source_object_id(&self) -> ObjectId {
        self.place
    }
    fn ui_cancel_place_build(&mut self) {
        self.ev += " cancelPlace";
        self.place = ObjectId::INVALID;
    }
    fn ui_prevent_left_click_deselection(&self) -> bool {
        self.prevent
    }
    fn ui_set_prevent_left_click_deselection(&mut self, on: bool) {
        self.prevent = on;
        self.ev += if on { " prevent1" } else { " prevent0" };
    }
    fn ui_first_selected_drawable(&self) -> Option<DrawableId> {
        self.selected.first().map(|&k| self.w.drawable_id(k))
    }
    fn ui_are_all_objects_selected(&self, objects: &[ObjectId]) -> bool {
        objects.iter().all(|o| {
            let k = (o.0 - self.w.first_object) as usize;
            self.selected.contains(&k)
        })
    }
    fn ui_selected_objects_controllable(&self) -> bool {
        self.selected.first().is_some_and(|&k| World::is_mine(k))
    }
    fn view_pick_drawable(
        &self,
        pixel: ICoord2D,
        _force_attack: bool,
        pick_type: UnsignedInt,
    ) -> Option<DrawableId> {
        let want = translate_pick_types_to_kindof(pick_type);
        World::list_order()
            .find(|&k| {
                SPECS[k].flags & 1 == 0
                    && World::kinds(k) & want != 0
                    && (SPECS[k].x - pixel.x).abs() <= 12
                    && (SPECS[k].y - pixel.y).abs() <= 12
            })
            .map(|k| self.w.drawable_id(k))
    }
    fn view_drawables_in_region(&self, region: &IRegion2D) -> Vec<DrawableId> {
        self.in_region(region)
            .into_iter()
            .map(|k| self.w.drawable_id(k))
            .collect()
    }
    fn view_screen_to_terrain(&self, pixel: ICoord2D) -> Option<Coord3D> {
        Some(Coord3D::new(pixel.x as f32, pixel.y as f32, 0.0))
    }
    fn view_position(&self) -> Coord3D {
        self.cam
    }
    fn view_user_look_at(&mut self, pos: Coord3D) {
        self.cam = pos;
        self.looks += 1;
        self.ev += &format!(" look{}:{}", f(pos.x), f(pos.y));
    }
    fn drawable(&self, id: DrawableId) -> Option<DrawableView> {
        self.w.index_of(id).map(|k| self.view(k))
    }
    fn evaluate_context_command_only(&mut self, id: DrawableId) -> T {
        self.w.index_of(id).map_or(T::MsgInvalid, World::context)
    }
    fn hotkey_squad(&self, group: Int) -> Option<Vec<SquadMember>> {
        let members: &[usize] = match group {
            1 => &[0, 1, 3],
            2 => &[5],
            _ => &[],
        };
        Some(
            members
                .iter()
                .map(|&k| SquadMember {
                    object: self.w.object_id(k),
                    drawable: self.w.drawable_id(k),
                    controlled_by_local: true,
                    structure: World::kinds(k) & kind_bit(K::Structure) != 0,
                    position: World::pos(k),
                })
                .collect(),
        )
    }
    fn drawable_list(&self) -> Vec<DrawableId> {
        World::list_order().map(|k| self.w.drawable_id(k)).collect()
    }
    fn can_player_garrison(&self, o: ObjectId) -> bool {
        World::can_garrison((o.0 - self.w.first_object) as usize)
    }
    fn double_click_time_ms(&self) -> UnsignedInt {
        self.w.double_click_ms
    }
}

impl zh_client_core::place_xlat::PlaceHost for Host {}
impl zh_client_core::command_xlat::CommandHost for Host {}
impl ClientHost for Host {
    fn client_frame(&self) -> u32 {
        5
    }
    fn ui_hint(&mut self, hint: UiHint, msg: &GameMessage) {
        let k = match hint {
            UiHint::BeginAreaSelect => "begin",
            UiHint::EndAreaSelect => "end",
            UiHint::Move => "move",
            UiHint::Attack => "attack",
            UiHint::ForceAttack => "force",
            UiHint::Mouseover => "over",
            UiHint::Command => "command",
            UiHint::Garrison => "garrison",
        };
        self.ev += &format!(" {k}{}", msg.message_type().as_i32());
    }
}

fn dump_msg(m: &GameMessage) -> String {
    let mut s = format!("T{}(", m.message_type().as_i32());
    for i in 0..m.get_argument_count() as i32 {
        if i > 0 {
            s.push(',');
        }
        let a = m.get_argument(i);
        match m.get_argument_data_type(i) {
            Dt::Integer => s += &format!("i{}", a.integer),
            Dt::Real => s += &format!("r{}", f(a.real)),
            Dt::Boolean => s += &format!("b{}", a.boolean),
            Dt::ObjectId => s += &format!("o{}", a.object_id.0),
            Dt::DrawableId => s += &format!("d{}", a.drawable_id.0),
            Dt::Location => {
                s += &format!(
                    "l{}:{}:{}",
                    f(a.location.x),
                    f(a.location.y),
                    f(a.location.z)
                )
            }
            Dt::Pixel => s += &format!("p{}:{}", a.pixel.x, a.pixel.y),
            Dt::PixelRegion => {
                s += &format!(
                    "g{}:{}:{}:{}",
                    a.pixel_region.lo.x,
                    a.pixel_region.lo.y,
                    a.pixel_region.hi.x,
                    a.pixel_region.hi.y
                )
            }
            other => s += &format!("?{}", other as i32),
        }
    }
    s + ")"
}

fn key_code(loader: &GameDataLoader, name: &str) -> u8 {
    let _ = loader;
    zh_assets::client_ini::command_map::KEY_NAMES
        .iter()
        .zip(zh_client_core::meta_tables::KEY_CODES)
        .find(|(n, _)| **n == name)
        .map(|(_, c)| c)
        .unwrap()
}

#[test]
fn selection_translator_matches_the_reference() {
    let Some(dir) = game_dir() else {
        zh_common::retail_skip!("retail data absent");
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &dir);
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let map = MetaMap::from_command_map(
        &loader.stores.client.command_map,
        &loader.stores.client.command_map_order,
    );

    let mut expected: BTreeMap<String, (u32, String)> = BTreeMap::new();
    for line in VECTORS.lines() {
        let l = line.trim().trim_end_matches(',');
        if !l.starts_with('{') {
            continue;
        }
        expected.insert(
            get_str(l, "field").unwrap().to_string(),
            (
                get_u32(l, "count").unwrap(),
                get_str(l, "fnv").unwrap().to_string(),
            ),
        );
    }
    let world = World {
        first_drawable: expected["firstDrawableId"].0 as i32,
        first_object: expected["firstObjectId"].0 as i32,
        double_click_ms: expected["doubleClickMs"].0,
    };
    let mut out = Out::default();

    // what the real Object and Drawable answer
    let probe = Host::new(World { ..world });
    for (k, sp) in SPECS.iter().enumerate() {
        let pos = World::pos(k);
        let hex = kind_mask(&template_kinds(sp.tmpl));
        out.put(
            "World",
            format!(
                "{k} {} d{} o{} kinds={:x}_{:x} sel={} msel={} loc={} rel={} cont=0 dead=0 hid={} dsel={} dmsel={} pos={}:{}:{} garrison={} ctx={}",
                sp.tmpl,
                probe.w.drawable_id(k).0,
                probe.w.object_id(k).0,
                (hex >> 64) as u64,
                hex as u64,
                World::object_selectable(k) as i32,
                World::mass_selectable(k) as i32,
                World::is_mine(k) as i32,
                World::relationship(k) as i32,
                (sp.flags & 1 != 0) as i32,
                World::object_selectable(k) as i32,
                World::mass_selectable(k) as i32,
                f(pos.x),
                f(pos.y),
                f(pos.z),
                World::can_garrison(k) as i32,
                World::context(k).as_i32(),
            ),
        );
    }
    for g in 0..10 {
        let mut l = format!("{g}");
        for m in probe.hotkey_squad(g).unwrap() {
            l += &format!(" o{}", m.object.0);
        }
        out.put("Squads", l);
    }

    let pool: Vec<u8> = vec![
        KEY_LCTRL,
        KEY_LSHIFT,
        KEY_LALT,
        key_code(&loader, "KEY_1"),
        key_code(&loader, "KEY_2"),
        key_code(&loader, "KEY_3"),
        key_code(&loader, "KEY_4"),
        key_code(&loader, "KEY_5"),
        KEY_A,
        KEY_Q,
        KEY_TAB,
        KEY_ESC,
    ];
    let injects = [
        T::MsgMetaCreateTeam1,
        T::MsgMetaCreateTeam2,
        T::MsgMetaSelectTeam1,
        T::MsgMetaSelectTeam1,
        T::MsgMetaSelectTeam2,
        T::MsgMetaSelectTeam4,
        T::MsgMetaAddTeam1,
        T::MsgMetaAddTeam2,
        T::MsgMetaViewTeam1,
        T::MsgMetaViewTeam2,
        T::MsgMetaViewTeam9,
        T::MsgMetaBeginForceattack,
        T::MsgMetaEndForceattack,
        T::MsgMetaOptions,
        T::MsgMouseoverDrawableHint,
    ];
    let gui_buttons = [
        GuiCommandView {
            command: GuiCommandType::AttackMove,
            options: 0,
        },
        GuiCommandView {
            command: GuiCommandType::Guard,
            options: 0,
        },
        GuiCommandView {
            command: GuiCommandType::FireWeapon,
            options: OPTION_ALLOW_SHRUBBERY_TARGET | OPTION_ALLOW_MINE_TARGET,
        },
    ];

    const SCENARIOS: u32 = 64;
    const FRAMES: u32 = 24;
    for s in 0..SCENARIOS {
        let mut g = Gen::new(s);
        let mut host = Host::new(World { ..world });
        host.alt_mouse = s % 4 == 3;
        host.max_select = if s % 5 == 4 { 3 } else { 0 };
        let mut kb = Keyboard::new();
        let mut mouse = Mouse::new();
        mouse.min_x = 0;
        mouse.max_x = 799;
        mouse.min_y = 0;
        mouse.max_y = 599;
        mouse.input_moves_absolute = true;
        mouse.drag_tolerance = 8;
        mouse.drag_tolerance_ms = 100;
        mouse.drag_tolerance_3d = 3;
        let mut stream = ClientStream::new();
        stream.attach_translator(
            Box::new(MetaEventTranslator::new(map.clone(), 8)),
            PRIORITY_META_EVENT,
        );
        stream.attach_translator(Box::new(SelectionTranslator::new()), PRIORITY_SELECTION);
        stream.attach_translator(Box::new(HintSpyTranslator), PRIORITY_HINT_SPY);
        let mut held = [false; 256];
        let mut btn = [MouseButtonState::Up; 3];
        let mut now: u32 = 1000;
        let mut scen = Digest::new();
        for fr in 0..FRAMES {
            let nk = g.next() % 3;
            for _ in 0..nk {
                let r = g.next();
                let key = pool[((r >> 8) as usize) % pool.len()] as usize;
                if held[key] {
                    kb.push_device_key(key as u8, KEY_STATE_UP);
                    held[key] = false;
                } else {
                    kb.push_device_key(key as u8, KEY_STATE_DOWN);
                    held[key] = true;
                }
            }
            if g.next() % 5 == 0 {
                match g.next() % 6 {
                    0 => host.prefer = !host.prefer,
                    1 => host.force_move = !host.force_move,
                    2 => {
                        let c = g.next() % 4;
                        host.gui = if c == 0 {
                            None
                        } else {
                            Some(gui_buttons[c as usize - 1])
                        };
                    }
                    3 => {
                        if g.next() % 4 == 0 {
                            host.quit = !host.quit;
                        }
                    }
                    4 => {
                        host.place = if host.place == ObjectId::INVALID {
                            host.w.object_id(5)
                        } else {
                            ObjectId::INVALID
                        }
                    }
                    _ => host.input_enabled = g.next() % 8 != 0,
                }
            }
            let nm = g.next() % 4;
            for _ in 0..nm {
                let op = g.next() % 10;
                let near = g.next() % 10;
                let k = (g.next() as usize) % SPECS.len();
                let jx = (g.next() % 13) as i32;
                let jy = (g.next() % 13) as i32;
                let rx = (g.next() % 800) as i32;
                let ry = (g.next() % 600) as i32;
                let mut io = MouseIO {
                    left_state: MouseButtonState::None,
                    right_state: MouseButtonState::None,
                    middle_state: MouseButtonState::None,
                    ..MouseIO::default()
                };
                if near < 7 || op == 9 || op == 5 {
                    io.pos.x = SPECS[k].x + jx - 6;
                    io.pos.y = SPECS[k].y + jy - 6;
                } else {
                    io.pos.x = rx;
                    io.pos.y = ry;
                }
                now += g.next() % 90 + 1;
                io.time = now;
                let toggle_left = if btn[0] == MouseButtonState::Up {
                    MouseButtonState::Down
                } else {
                    MouseButtonState::Up
                };
                let toggle_right = if btn[2] == MouseButtonState::Up {
                    MouseButtonState::Down
                } else {
                    MouseButtonState::Up
                };
                let mut emit = |l: MouseButtonState, r: MouseButtonState| {
                    let mut e = io;
                    e.left_state = l;
                    e.right_state = r;
                    e.time = now;
                    if l != MouseButtonState::None {
                        btn[0] = l;
                    }
                    if r != MouseButtonState::None {
                        btn[2] = r;
                    }
                    mouse.push_device_event(e);
                    now += 5;
                };
                use MouseButtonState::{DoubleClick, Down, None as No, Up};
                if op <= 2 || op == 8 {
                    emit(toggle_left, No);
                } else if op == 3 || op == 4 {
                    emit(No, toggle_right);
                } else if op == 5 {
                    emit(Down, No);
                    emit(Up, No);
                    emit(DoubleClick, No);
                    emit(Up, No);
                } else if op == 6 {
                    emit(No, Down);
                    emit(No, Up);
                } else if op == 7 {
                    emit(DoubleClick, No);
                } else if op == 9 {
                    emit(Down, No);
                    emit(Up, No);
                }
            }
            if g.next() % 6 == 0 {
                let t = injects[(g.next() as usize) % injects.len()];
                let mut hm = GameMessage::new(t, 0);
                if t == T::MsgMouseoverDrawableHint {
                    let k = (g.next() as usize) % SPECS.len();
                    hm.append_drawable_id_argument(host.w.drawable_id(k));
                }
                stream.list.append_message(hm);
            }
            host.ev.clear();
            kb.update(1_000_000, &mut stream.list);
            mouse.update();
            kb.create_stream_messages(&mut stream.list);
            mouse.create_stream_messages(kb.modifier_flags(), &mut stream.list);
            let chain = stream.propagate_messages(&kb, &mouse, &mut host);
            let fl = format!(
                "F{fr} mods={} pos={}:{}",
                kb.modifier_flags(),
                mouse.position().x,
                mouse.position().y
            );
            scen.add(&fl);
            out.put("Chain", format!("{s}|{fl}"));
            for m in &chain {
                let ml = dump_msg(m);
                scen.add(&ml);
                out.put("Chain", format!("{s}|{ml}"));
            }
            let mut st = format!("F{fr} sel=");
            for &k in &host.selected {
                st += &format!("{},", host.w.drawable_id(k).0);
            }
            st += &format!(
                " fa={} pref={} gui={} cur={} msgs={} looks={} pos={}:{} place={} prevent={} lock={} ev={}",
                host.force_attack as i32,
                host.prefer as i32,
                host.gui.map_or(-1, |c| c.command as i32),
                host.cursor,
                host.messages,
                host.looks,
                f(host.cam.x),
                f(host.cam.y),
                host.place.0,
                host.prevent as i32,
                host.lock as i32,
                host.ev
            );
            scen.add(&st);
            out.put("Ui", format!("{s}|{st}"));
        }
        out.cats.insert(format!("Scenario{s:02}"), scen);
    }

    if let Ok(path) = std::env::var("INPUT_ORDERS_DUMP") {
        std::fs::write(path, out.lines.join("\n") + "\n").unwrap();
    }
    let mut bad = Vec::new();
    for (field, d) in &out.cats {
        let (count, digest) = &expected[field];
        if u64::from(*count) != d.n || *digest != format!("{:016x}", d.h) {
            bad.push(format!(
                "{field}: {} lines {:016x}, reference {count} {digest}",
                d.n, d.h
            ));
        }
    }
    assert!(
        bad.is_empty(),
        "digests differ from the reference:\n{}",
        bad.join("\n")
    );
}
