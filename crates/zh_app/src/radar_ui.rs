//! The radar window (`ControlBar.wnd:LeftHUD`): the minimap terrain, the object dots, the shroud,
//! the view box and the event flashes, and the clicks on it.
//!
//! Reference: `vendor/GeneralsX/Core/GameEngineDevice/Source/W3DDevice/Common/System/W3DRadar.cpp`
//! (`W3DRadar::draw`: the terrain image, `renderObjectList`'s two by two blips, the shroud image,
//! `drawEvents`, `drawViewBox` and `reconstructViewBox`; `W3DLeftHUDDraw` in `W3DControlBar.cpp`
//! hands it the window less a pixel all round) and `Radar.cpp` (`radarToWorld`, the event rules)
//! through [`zh_client_core::radar`].
//!
//! Differences, all in how it is drawn: the terrain is one 128 by 128 texture, uploaded once per
//! map. The dots, the shroud and the box are quads drawn over it each frame, where the reference
//! rewrites an overlay and a shroud texture every few frames. A radar event is an outline
//! that shrinks and fades over its life, not `drawSingleGenericEvent`'s rotating lines; the
//! events are made here from the local player's objects losing health
//! (`Object::attemptDamage` calls `tryUnderAttackEvent` in the reference). A terrain cell's
//! colour is the mean of its source tile in the tile atlas (`getTerrainColorAt`), and a bridge
//! does not recolour its cells. Not drawn: the hero icons and beacon events.

use zh_client_core::radar::{
    AttackedObject, Radar, RadarEventType, RadarPriority, RadarTerrain, UnderAttackReaction,
    RADAR_CELL_HEIGHT,
    RADAR_CELL_WIDTH,
};
use zh_common::math::{Coord3D, ICoord2D, RGBColor, Region3D};
use zh_common::types::{ObjectId, Real};
use zh_logic::object::thing::ThingTerrainAccess;
use zh_logic::player::radar::RadarPriorityType;
use zh_logic::rules::kind_of::KindOfType;
use zh_logic::sim::{SimContext, SimView};
use zh_logic::spatial::partition_shroud::CellShroudStatus;
use zh_render::{Image, OverlayQuad};

use crate::render::MapScene;
use crate::view::TacticalView;

/// The overlay id of the minimap terrain texture.
pub const RADAR_TEXTURE_ID: u64 = 1 << 40;

/// `MAP_XY_FACTOR`.
const MAP_XY_FACTOR: Real = 10.0;

/// The shroud is recomputed this many logic frames apart.
const SHROUD_REFRESH_FRAMES: u32 = 15;

/// What the radar asks of the terrain, over the simulation and the map's tile colours.
struct MapTerrain<'a> {
    sim: &'a SimContext,
    scene: Option<&'a MapScene>,
}

impl RadarTerrain for MapTerrain<'_> {
    fn extent(&self) -> Region3D {
        self.sim
            .terrain
            .terrain_logic()
            .map_or_else(Region3D::default, |t| t.extent())
    }
    fn ground_height(&self, x: Real, y: Real) -> Real {
        self.sim.terrain.get_ground_height(x, y, None)
    }
    fn is_underwater(&self, x: Real, y: Real) -> Option<(Real, Real)> {
        let (mut water, mut ground) = (0.0, 0.0);
        let under = self.sim.terrain.terrain_logic()?.is_underwater(
            x,
            y,
            Some(&mut water),
            Some(&mut ground),
        );
        (under != 0).then_some((water, ground))
    }
    fn terrain_color_at(&self, x: Real, y: Real) -> RGBColor {
        let Some(scene) = self.scene else {
            return RGBColor {
                red: 0.35,
                green: 0.4,
                blue: 0.3,
            };
        };
        let (w, h, border) = scene.cell_dims;
        let mut ix = (x / MAP_XY_FACTOR).floor() as i32 + border;
        let mut iy = (y / MAP_XY_FACTOR).floor() as i32 + border;
        ix = ix.clamp(0, (w - 1).max(0));
        iy = iy.clamp(0, (h - 1).max(0));
        let tile = scene
            .cell_tiles
            .get((iy * w + ix) as usize)
            .map_or(0, |&t| (t >> 2) as usize);
        let [r, g, b] = scene.tile_means.get(tile).copied().unwrap_or([0; 3]);
        RGBColor {
            red: f32::from(r) / 255.0,
            green: f32::from(g) / 255.0,
            blue: f32::from(b) / 255.0,
        }
    }
    fn water_radar_color(&self) -> RGBColor {
        // `WaterTransparency::m_radarColor`'s default is bluish; Water.ini may differ.
        RGBColor {
            red: 140.0 / 255.0,
            green: 140.0 / 255.0,
            blue: 1.0,
        }
    }
}

/// The radar of a running game.
pub struct RadarUi {
    pub radar: Radar,
    /// The terrain texture, 128 by 128, north at the top.
    pub terrain: Image,
    /// Counts the times the terrain picture was made again (`TheRadar->refreshTerrain`), for the
    /// texture's upload.
    pub terrain_version: u32,
    /// The last health ratio seen of each of the local player's objects.
    health: std::collections::BTreeMap<ObjectId, f32>,
    /// Shroud runs `(x0, x1, cell_y, fog)` in radar cells, and the frame they were made.
    shroud: Vec<(i32, i32, i32, bool)>,
    shroud_frame: Option<u32>,
    /// What each under attack event of the last [`observe`](Self::observe) asks for: the
    /// radar sounds and the EVA lines (`Radar::tryUnderAttackEvent`'s reaction), with the place.
    pub reactions: Vec<(UnderAttackReaction, Coord3D)>,
}

fn argb(c: i32) -> [f32; 4] {
    let c = c as u32;
    let ch = |shift: u32| ((c >> shift) & 0xff) as f32 / 255.0;
    [ch(16), ch(8), ch(0), 1.0]
}

/// The colour of an object's radar dot: its custom colour if a script set one, else its player's,
/// else grey (`assignObjectColorToRadarObject`).
pub(crate) fn blip_color(player_color: Option<i32>, custom: i32) -> [f32; 4] {
    match (player_color, custom) {
        (None, 0) => [0.7; 4],
        (None, custom) => argb(custom),
        (Some(p), custom) => argb(zh_client_core::house_color::indicator_color(custom, p)),
    }
}

#[cfg(test)]
mod blip_tests {
    use super::*;

    #[test]
    fn a_scripted_colour_replaces_the_players_on_the_radar() {
        let red = 0x00ff_0000;
        let blue = 0x0000_00ff;
        assert_eq!(blip_color(Some(red), 0), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(blip_color(Some(red), blue), [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(blip_color(None, 0), [0.7; 4]);
        assert_eq!(blip_color(None, blue), [0.0, 0.0, 1.0, 1.0]);
    }
}

impl RadarUi {
    /// `Radar::refreshTerrain`: the terrain picture is read again from the ground as it is now (a
    /// flood wave has changed the water).
    pub fn refresh_terrain(&mut self, sim: &SimContext, scene: Option<&MapScene>) {
        let fresh = Self::new(sim, scene);
        self.terrain = fresh.terrain;
        self.terrain_version += 1;
    }

    /// The radar of a map (`Radar::newMap` and `W3DRadar::buildTerrainTexture`).
    pub fn new(sim: &SimContext, scene: Option<&MapScene>) -> Self {
        let mut radar = Radar::new();
        let terrain = MapTerrain { sim, scene };
        radar.new_map(&terrain);
        let colors = radar.build_terrain_colors(&terrain);
        let (w, h) = (RADAR_CELL_WIDTH as usize, RADAR_CELL_HEIGHT as usize);
        let mut rgba = vec![0u8; w * h * 4];
        for row in 0..h {
            // Radar y grows to the north; the picture's rows grow to the south.
            let src = (h - 1 - row) * w;
            for x in 0..w {
                let c = colors[src + x];
                let i = (row * w + x) * 4;
                rgba[i] = (c >> 16) as u8;
                rgba[i + 1] = (c >> 8) as u8;
                rgba[i + 2] = c as u8;
                rgba[i + 3] = 255;
            }
        }
        Self {
            radar,
            terrain: Image {
                width: w as u32,
                height: h as u32,
                rgba,
            },
            terrain_version: 0,
            health: Default::default(),
            shroud: Vec::new(),
            shroud_frame: None,
            reactions: Vec::new(),
        }
    }

    /// `rts::localPlayerHasRadar`.
    pub fn player_has_radar(sim: &SimContext) -> bool {
        let local = sim.world.players.local_player();
        sim.world
            .players
            .player(local)
            .and_then(|p| p.default_team)
            .is_some_and(|team| {
                let (radar, _) = sim.player_radar_counts(team);
                radar > 0
            })
    }

    /// One logic frame: the events that expire, and an under attack event for each of the local
    /// player's objects that lost health since the last frame.
    pub fn observe(&mut self, sim: &SimContext, frame: u32) {
        self.radar.update(frame);
        self.reactions.clear();
        let local = sim.world.players.local_player();
        let mut seen = std::collections::BTreeMap::new();
        for slot in sim.world.objects.world_iter() {
            let Some(rec) = sim.world.objects.get(slot) else {
                continue;
            };
            if rec.is_effectively_dead() != 0
                || sim.player_of_team(rec.team_id).map(|p| p.index) != Some(local)
            {
                continue;
            }
            let ratio = sim.object_health_ratio(slot);
            if let Some(&before) = self.health.get(&rec.id) {
                if ratio < before - 0.0001 {
                    let t = rec.thing.get_template(&sim.rules.thing_factory);
                    let p = *rec.thing.get_position();
                    let attacked = AttackedObject {
                        infantry_or_vehicle: t.is_kind_of(KindOfType::Infantry) != 0
                            || t.is_kind_of(KindOfType::Vehicle) != 0,
                        harvester: t.is_kind_of(KindOfType::Harvester) != 0,
                        structure_for_victory: t.is_kind_of(KindOfType::Structure) != 0,
                        controlled_by_local: true,
                        ally_of_viewed: true,
                    };
                    let at = Coord3D::new(p.x, p.y, p.z);
                    let reaction = self.radar.try_under_attack_event(&at, &attacked, frame);
                    if reaction != UnderAttackReaction::None {
                        self.reactions.push((reaction, at));
                    }
                }
            }
            seen.insert(rec.id, ratio);
        }
        self.health = seen;
    }

    /// The part of the radar window the map is drawn in: the window less a pixel all round
    /// (`W3DLeftHUDDraw`).
    pub fn draw_area(window: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
        (window.0 + 1, window.1 + 1, window.2 - 2, window.3 - 2)
    }

    /// `RadarWindowInput`: the world point under a pixel of the radar window, if the pixel is on
    /// the map's picture.
    pub fn pixel_to_world(
        &self,
        sim: &SimContext,
        scene: Option<&MapScene>,
        window: (i32, i32, i32, i32),
        pixel: (i32, i32),
    ) -> Option<Coord3D> {
        let (x, y, w, h) = Self::draw_area(window);
        let terrain = MapTerrain { sim, scene };
        self.radar.screen_pixel_to_world(
            ICoord2D {
                x: pixel.0,
                y: pixel.1,
            },
            ICoord2D { x, y },
            ICoord2D { x: w, y: h },
            &terrain,
        )
    }

    fn cell_to_pixel(ul: ICoord2D, size: (i32, i32), cx: f32, cy: f32) -> (f32, f32) {
        (
            ul.x as f32 + cx * size.0 as f32 / RADAR_CELL_WIDTH as f32,
            ul.y as f32
                + (RADAR_CELL_HEIGHT as f32 - 1.0 - cy) * size.1 as f32 / RADAR_CELL_HEIGHT as f32,
        )
    }

    /// The quads of the radar in `window`, back to front, for the logic frame `frame` as seen by
    /// `viewer` (`None`: no shroud).
    pub fn quads(
        &mut self,
        sim: &SimContext,
        view: &TacticalView,
        viewer: Option<i32>,
        window: (i32, i32, i32, i32),
        frame: u32,
        out: &mut Vec<OverlayQuad>,
    ) {
        let (px, py, w, h) = Self::draw_area(window);
        if w <= 0 || h <= 0 || !Self::player_has_radar(sim) {
            return;
        }
        let (ul, lr) = self.radar.find_draw_positions(px, py, w, h);
        let size = (lr.x - ul.x, lr.y - ul.y);
        // Black outside the map's picture, then the terrain.
        out.push(OverlayQuad::fill(
            px as f32,
            py as f32,
            w as f32,
            h as f32,
            [0.0, 0.0, 0.0, 1.0],
        ));
        out.push(OverlayQuad {
            rect: [ul.x as f32, ul.y as f32, lr.x as f32, lr.y as f32],
            uv: [0.0, 0.0, 1.0, 1.0],
            color: [1.0; 4],
            texture: Some(RADAR_TEXTURE_ID),
            rotated: false,
        });
        let (sx, sy) = (
            size.0 as f32 / RADAR_CELL_WIDTH as f32,
            size.1 as f32 / RADAR_CELL_HEIGHT as f32,
        );
        // The dots: two by two cells at the object's cell, in the colour of its player.
        let local = sim.world.players.local_player();
        let ext = self.radar.map_extent;
        let (cw, ch) = (
            ext.width() / RADAR_CELL_WIDTH as f32,
            ext.height() / RADAR_CELL_HEIGHT as f32,
        );
        for slot in sim.world.objects.world_iter() {
            let Some(rec) = sim.world.objects.get(slot) else {
                continue;
            };
            if rec.is_effectively_dead() != 0 {
                continue;
            }
            let priority = sim.radar_priority(slot);
            if matches!(
                priority,
                RadarPriorityType::Invalid | RadarPriorityType::NotOnRadar
            ) {
                continue;
            }
            let owner = sim.player_of_team(rec.team_id);
            let mine = owner.map(|p| p.index) == Some(local);
            let p = *rec.thing.get_position();
            if let Some(v) = viewer {
                let shrouded = sim
                    .world
                    .partition
                    .shroud_status_at(v, &Coord3D::new(p.x, p.y, p.z))
                    == CellShroudStatus::Shrouded;
                if shrouded && !mine {
                    continue;
                }
            }
            let (cx, cy) = ((p.x / cw).floor(), (p.y / ch).floor());
            if !(0.0..RADAR_CELL_WIDTH as f32).contains(&cx)
                || !(0.0..RADAR_CELL_HEIGHT as f32).contains(&cy)
            {
                continue;
            }
            // `assignObjectColorToRadarObject`: the object's indicator colour (a script's custom
            // colour, else its player's).
            let color = blip_color(owner.map(|p| p.color), rec.indicator_color);
            let (x, y) = Self::cell_to_pixel(ul, size, cx, cy + 1.0);
            out.push(OverlayQuad::fill(x, y, 2.0 * sx, 2.0 * sy, color));
        }
        // The shroud over them.
        if let Some(v) = viewer {
            if self
                .shroud_frame
                .is_none_or(|f| frame.wrapping_sub(f) >= SHROUD_REFRESH_FRAMES)
            {
                self.shroud_frame = Some(frame);
                self.shroud = Self::shroud_runs(sim, &self.radar, v);
            }
            for &(x0, x1, y, fog) in &self.shroud {
                let (x, yy) = Self::cell_to_pixel(ul, size, x0 as f32, y as f32);
                let alpha = if fog { 0.45 } else { 0.92 };
                out.push(OverlayQuad::fill(
                    x,
                    yy,
                    (x1 - x0) as f32 * sx,
                    sy,
                    [0.0, 0.0, 0.0, alpha],
                ));
            }
        }
        // The events: an outline that closes in on the spot and fades.
        for e in self.radar.events.iter().filter(|e| e.active) {
            let life = e.die_frame.saturating_sub(e.create_frame).max(1) as f32;
            let t = (frame.saturating_sub(e.create_frame) as f32 / life).clamp(0.0, 1.0);
            let (x, y) = Self::cell_to_pixel(
                ul,
                size,
                e.radar_loc.x as f32 + 0.5,
                e.radar_loc.y as f32 + 0.5,
            );
            let half = 14.0 * (1.0 - t) + 4.0;
            let c = e.color1;
            let color = [
                c.red as f32 / 255.0,
                c.green as f32 / 255.0,
                c.blue as f32 / 255.0,
                (1.0 - t * 0.7).clamp(0.0, 1.0),
            ];
            out.extend(OverlayQuad::open(
                x - half,
                y - half,
                half * 2.0,
                half * 2.0,
                2.0,
                color,
            ));
        }
        // The view box: the camera's footprint at the map's average height.
        let z = self.radar.terrain_average_z;
        let corners = [
            (0, 0),
            (view.width, 0),
            (view.width, view.height),
            (0, view.height),
        ];
        let mut points = Vec::new();
        for (sx_, sy_) in corners {
            let Some(g) = view.screen_to_ground(sx_, sy_, z) else {
                return;
            };
            let r = self.radar.world_to_radar(&g);
            points.push(Self::cell_to_pixel(ul, size, r.x as f32, r.y as f32));
        }
        let clip = (px as f32, py as f32, (px + w) as f32, (py + h) as f32);
        for i in 0..4 {
            let (a, b) = (points[i], points[(i + 1) % 4]);
            let color = if i < 2 {
                [225.0 / 255.0, 225.0 / 255.0, 0.0, 1.0]
            } else {
                [158.0 / 255.0, 158.0 / 255.0, 0.0, 1.0]
            };
            let steps = (b.0 - a.0).abs().max((b.1 - a.1).abs()).ceil().max(1.0) as i32;
            for s in 0..=steps {
                let f = s as f32 / steps as f32;
                let (x, y) = (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f);
                if x >= clip.0 && x < clip.2 && y >= clip.1 && y < clip.3 {
                    out.push(OverlayQuad::fill(x, y, 1.0, 1.0, color));
                }
            }
        }
    }

    /// The shrouded and fogged cells of the viewer as runs along each row.
    fn shroud_runs(sim: &SimContext, radar: &Radar, viewer: i32) -> Vec<(i32, i32, i32, bool)> {
        let mut runs = Vec::new();
        for y in 0..RADAR_CELL_HEIGHT {
            let mut run: Option<(i32, bool)> = None;
            for x in 0..=RADAR_CELL_WIDTH {
                let state = (x < RADAR_CELL_WIDTH)
                    .then(|| {
                        let p = radar.radar_to_world_2d(ICoord2D { x, y });
                        match sim.world.partition.shroud_status_at(viewer, &p) {
                            CellShroudStatus::Shrouded => Some(false),
                            CellShroudStatus::Fogged => Some(true),
                            _ => None,
                        }
                    })
                    .flatten();
                match (run, state) {
                    (Some((x0, fog)), s) if s != Some(fog) => {
                        runs.push((x0, x, y, fog));
                        run = s.map(|f| (x, f));
                    }
                    (None, Some(f)) => run = Some((x, f)),
                    _ => {}
                }
            }
        }
        runs
    }

    /// An under attack event for the tests and a script: the same rate limit as the game's.
    pub fn flash(&mut self, pos: &Coord3D, frame: u32) -> bool {
        self.radar
            .try_event(RadarEventType::UnderAttack, pos, frame)
    }
}

/// `RadarPriority` of the client radar for a logic priority, kept for the dot lists.
pub fn client_priority(p: RadarPriorityType) -> RadarPriority {
    match p {
        RadarPriorityType::Invalid => RadarPriority::Invalid,
        RadarPriorityType::NotOnRadar => RadarPriority::NotOnRadar,
        RadarPriorityType::Structure => RadarPriority::Structure,
        RadarPriorityType::Unit => RadarPriority::Unit,
        RadarPriorityType::LocalUnitOnly => RadarPriority::LocalUnitOnly,
    }
}
