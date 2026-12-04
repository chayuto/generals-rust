//! The radar window (`ControlBar.wnd:LeftHUD`): the minimap terrain, the object dots, the shroud,
//! the view box and the event flashes, and the clicks on it.
//!
//! Reference: `vendor/GeneralsX/Core/GameEngineDevice/Source/W3DDevice/Common/System/W3DRadar.cpp`
//! (`W3DRadar::draw`: the terrain image, `renderObjectList`'s two by two blips, the shroud image,
//! `drawEvents`, `drawViewBox` and `reconstructViewBox`; `W3DLeftHUDDraw` in `W3DControlBar.cpp`
//! hands it the window less a pixel all round) and `Radar.cpp` (`radarToWorld`, the event rules)
//! through [`zh_client_core::radar`].
//!
//! The events are the logic's (`SimWorld::radar`, raised where the reference raises them and
//! saved with the game) and the client's own (beacon pulses and the information event of a
//! beacon placed); each is drawn as `drawSingleGenericEvent` and `drawSingleBeaconEvent` draw it
//! (`zh_client_core::radar::event_marker`). What goes with an event, its message line, sound and
//! announcer line, comes from the logic's `SimWorld::radar_feedback` and is kept in
//! [`reactions`](RadarUi::reactions) for the app to show.
//!
//! Differences, all in how it is drawn: the terrain is one 128 by 128 texture, uploaded once per
//! map. The dots, the shroud and the box are quads drawn over it each frame, where the reference
//! rewrites an overlay and a shroud texture every few frames, and a marker's lines are rows of
//! one pixel quads. A terrain cell's colour is the mean of its source tile in the tile atlas
//! (`getTerrainColorAt`), and a bridge does not recolour its cells. Not drawn: the hero icons.

use zh_client_core::radar::{
    event_from_logic, event_marker, newest_event_loc, Radar, RadarEvent, RadarEventType,
    RadarPriority, RadarReaction, RadarTerrain, UnderAttackReaction, MAX_RADAR_EVENTS,
    RADAR_CELL_HEIGHT, RADAR_CELL_WIDTH,
};
use zh_common::math::{Coord3D, ICoord2D, RGBColor, Region3D};
use zh_common::types::Real;
use zh_logic::object::thing::ThingTerrainAccess;
use zh_logic::player::radar::RadarPriorityType;
use zh_logic::sim::{RadarFeedback, SimContext, SimView};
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
    /// The create frame of each logic event slot whose first drawing was announced
    /// (`soundPlayed`), and the same for the client's own events.
    announced_logic: [Option<u32>; MAX_RADAR_EVENTS],
    announced_client: [Option<u32>; MAX_RADAR_EVENTS],
    /// Shroud runs `(x0, x1, cell_y, fog)` in radar cells, and the frame they were made.
    shroud: Vec<(i32, i32, i32, bool)>,
    shroud_frame: Option<u32>,
    /// What the events of the last [`observe`](Self::observe) ask for, in order: the message
    /// line, the sound and the announcer's line of each ([`RadarReaction`]), with the place.
    pub reactions: Vec<(RadarReaction, Coord3D)>,
    /// The `HeroReticle` mapped image as a quad (its texture and uv; the rectangle is replaced)
    /// and its size in pixels, for `W3DRadar::drawIcons`. `None` draws no hero icons.
    pub hero_reticle: Option<(OverlayQuad, (i32, i32))>,
}

/// What a completed upgrade tells the player ([`RadarUi::upgrade_feedback`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpgradeFeedback {
    /// The string table label of the upgrade's name, for `UPGRADE:UpgradeComplete`.
    pub display_name_label: String,
    /// The object that researched it: the sounds follow it.
    pub object: zh_common::types::ObjectId,
    /// The audio events to play at the object, in order.
    pub sounds: Vec<String>,
    /// The announcer's line, when there was no research sound.
    pub eva: Option<&'static str>,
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
            announced_logic: [None; MAX_RADAR_EVENTS],
            announced_client: [None; MAX_RADAR_EVENTS],
            shroud: Vec::new(),
            shroud_frame: None,
            reactions: Vec::new(),
            hero_reticle: None,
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

    /// `W3DRadar::drawIcons`: the rectangle of the hero reticle of each hero the local player
    /// has on the radar (`isHero`, not dead, a priority the radar shows), over the map's picture
    /// at `ul` with `size`, for an icon of `icon` pixels.
    pub fn hero_icon_rects(
        &self,
        sim: &SimContext,
        ul: ICoord2D,
        size: ICoord2D,
        icon: ICoord2D,
    ) -> Vec<[i32; 4]> {
        // `m_localObjectList` holds the objects `isLocallyControlled`.
        let local = sim.local_player_index();
        let mut out = Vec::new();
        for slot in sim.world.objects.world_iter() {
            let Some(rec) = sim.world.objects.get(slot) else {
                continue;
            };
            if rec.is_effectively_dead() != 0
                || sim.player_of_team(rec.team_id).map(|p| p.index) != Some(local)
                || matches!(
                    sim.radar_priority(slot),
                    RadarPriorityType::Invalid | RadarPriorityType::NotOnRadar
                )
                || !sim.object_is_hero(slot)
            {
                continue;
            }
            out.push(self.radar.hero_icon_rect(rec.thing.get_position(), ul, size, icon));
        }
        out
    }

    /// One logic frame (or several: what the logic wrote since the app last drained it): the
    /// client's events that expire, and a reaction for each message the logic's radar calls
    /// left in `SimWorld::radar_feedback` and for each event drawn for the first time.
    pub fn observe(&mut self, sim: &SimContext, frame: u32) {
        self.radar.update(frame);
        self.reactions.clear();
        for feedback in &sim.world.radar_feedback {
            match *feedback {
                RadarFeedback::UnderAttack { pos, kind } => self
                    .reactions
                    .push((RadarReaction::UnderAttack(UnderAttackReaction::from(kind)), pos)),
                RadarFeedback::Infiltration { pos } => {
                    self.reactions.push((RadarReaction::Infiltration, pos))
                }
                RadarFeedback::StealthDiscovered { eva } => self.reactions.push((
                    RadarReaction::StealthDiscovered { eva },
                    Coord3D::default(),
                )),
                RadarFeedback::StealthNeutralized { eva } => self.reactions.push((
                    RadarReaction::StealthNeutralized { eva },
                    Coord3D::default(),
                )),
                // The announcer's line alone (the app queues it by name), and the upgrade's
                // lines, which need the rules and the string table ([`Self::upgrade_feedback`]).
                RadarFeedback::Eva { .. } | RadarFeedback::UpgradeComplete { .. } => {}
            }
        }
        // `W3DRadar::drawEvents` plays `RadarEvent` the first time it draws an event, which only
        // happens while the player has a radar.
        if Self::player_has_radar(sim) {
            let logic: Vec<RadarEvent> = (0..MAX_RADAR_EVENTS)
                .map(|i| sim.world.radar.event(i).map(|e| event_from_logic(&e)))
                .map(Option::unwrap_or_default)
                .collect();
            Self::announce(&logic, &mut self.announced_logic, &mut self.reactions);
            let client = self.radar.events;
            Self::announce(&client, &mut self.announced_client, &mut self.reactions);
        }
    }

    /// The announcer's lines the logic's radar calls asked for in the last frames.
    pub fn eva_lines(sim: &SimContext) -> Vec<&'static str> {
        sim.world
            .radar_feedback
            .iter()
            .filter_map(|f| match f {
                RadarFeedback::Eva { message } => Some(*message),
                _ => None,
            })
            .collect()
    }

    /// What `ProductionUpdate` tells the local player of the upgrades completed in the last
    /// frames (`ProductionUpdate.cpp:880`): the `UPGRADE:UpgradeComplete` message with the
    /// upgrade's display name, the research sound or, for an upgrade without a valid one, the
    /// `UPGRADECOMPLETE` announcer line, and the unit specific sound at the object.
    /// `valid_sound` is `TheAudio->isValidAudioEvent`.
    pub fn upgrade_feedback(sim: &SimContext, valid_sound: &dyn Fn(&str) -> bool) -> Vec<UpgradeFeedback> {
        let mut out = Vec::new();
        for f in &sim.world.radar_feedback {
            let RadarFeedback::UpgradeComplete { upgrade, object } = *f else {
                continue;
            };
            let Some(template) = sim.rules.upgrade_center.find_upgrade_by_key(upgrade) else {
                continue;
            };
            let mut sounds = Vec::new();
            let mut eva = None;
            let research = template.research_complete_sound();
            if valid_sound(research) {
                sounds.push(research.to_owned());
            } else {
                eva = Some("UPGRADECOMPLETE");
            }
            let specific = template.unit_specific_sound();
            if !specific.is_empty() {
                sounds.push(specific.to_owned());
            }
            out.push(UpgradeFeedback {
                display_name_label: template.display_name_label().to_owned(),
                object,
                sounds,
                eva,
            });
        }
        out
    }

    /// An event nobody has announced yet (an active one that is not the fake one or a beacon
    /// pulse) makes the `RadarEvent` sound once.
    fn announce(
        events: &[RadarEvent],
        announced: &mut [Option<u32>; MAX_RADAR_EVENTS],
        out: &mut Vec<(RadarReaction, Coord3D)>,
    ) {
        for (e, seen) in events.iter().zip(announced.iter_mut()) {
            if !e.active || e.kind == RadarEventType::Fake || e.kind == RadarEventType::Invalid {
                continue;
            }
            if *seen != Some(e.create_frame) {
                *seen = Some(e.create_frame);
                if e.kind != RadarEventType::BeaconPulse {
                    out.push((RadarReaction::EventDrawn, e.world_loc));
                }
            }
        }
    }

    /// Every event the radar draws: the logic's and then the client's, active ones only.
    pub fn draw_events(&self, sim: &SimContext) -> Vec<RadarEvent> {
        (0..MAX_RADAR_EVENTS)
            .filter_map(|i| sim.world.radar.event(i))
            .map(|e| event_from_logic(&e))
            .chain(self.radar.events.iter().copied())
            .filter(|e| e.active)
            .collect()
    }

    /// `Radar::getLastEventLoc`, the place the space bar looks at: the newer of the logic's last
    /// event (which a save keeps) and the client's.
    pub fn last_event_loc(&self, sim: &SimContext) -> Option<Coord3D> {
        Self::last_event_of(sim, Some(&self.radar))
    }

    /// [`last_event_loc`](Self::last_event_loc) for a game whose radar window is not made (the
    /// space bar needs no radar).
    pub fn last_event_of(sim: &SimContext, client: Option<&Radar>) -> Option<Coord3D> {
        let logic = usize::try_from(sim.world.radar.last_radar_event())
            .ok()
            .and_then(|i| sim.world.radar.event(i))
            .map(|e| (e.create_frame, e.world_loc));
        newest_event_loc(logic, client.and_then(Radar::last_event))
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
        // The hero icons (`W3DRadar::drawIcons`).
        if let Some((template, icon)) = self.hero_reticle {
            let size_px = ICoord2D { x: size.0, y: size.1 };
            for r in self.hero_icon_rects(sim, ul, size_px, ICoord2D { x: icon.0, y: icon.1 }) {
                let mut quad = template;
                quad.rect = [r[0] as f32, r[1] as f32, r[2] as f32, r[3] as f32];
                out.push(quad);
            }
        }
        // The events (`W3DRadar::drawEvents`), clipped to the map's picture.
        for e in self.draw_events(sim) {
            if let Some(lines) = event_marker(&e, frame, ul, ICoord2D { x: size.0, y: size.1 }) {
                for line in lines {
                    Self::line(&mut *out, line.from, line.to, line.from_color, line.to_color, (ul, lr));
                }
            }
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

    /// A one pixel line from `a` to `b` whose colour (RGBA bytes) goes from `ca` to `cb`, the
    /// part of it inside `clip` (`TheDisplay->drawLine` after `ClipLine2D`).
    fn line(
        out: &mut Vec<OverlayQuad>,
        a: ICoord2D,
        b: ICoord2D,
        ca: [u8; 4],
        cb: [u8; 4],
        clip: (ICoord2D, ICoord2D),
    ) {
        let steps = (b.x - a.x).abs().max((b.y - a.y).abs()).max(1);
        for s in 0..=steps {
            let f = s as f32 / steps as f32;
            let x = a.x + ((b.x - a.x) as f32 * f).round() as i32;
            let y = a.y + ((b.y - a.y) as f32 * f).round() as i32;
            if x < clip.0.x || x > clip.1.x || y < clip.0.y || y > clip.1.y {
                continue;
            }
            let ch = |i: usize| (ca[i] as f32 + (cb[i] as f32 - ca[i] as f32) * f) / 255.0;
            out.push(OverlayQuad::fill(
                x as f32,
                y as f32,
                1.0,
                1.0,
                [ch(0), ch(1), ch(2), ch(3)],
            ));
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

#[cfg(test)]
mod event_tests {
    use super::*;
    use zh_logic::player::radar::RadarEventType as L;
    use zh_logic::sim::UnderAttackKind;

    fn sim_with_radar() -> SimContext {
        let mut sim = SimContext::default();
        sim.world.radar.configure_extent(&Region3D {
            lo: Coord3D::new(0.0, 0.0, 0.0),
            hi: Coord3D::new(1280.0, 1280.0, 40.0),
        });
        sim
    }

    fn radar_ui(sim: &SimContext) -> RadarUi {
        RadarUi::new(sim, None)
    }

    #[test]
    fn the_logics_feedback_becomes_reactions_with_their_message_lines() {
        let mut sim = sim_with_radar();
        let at = Coord3D::new(10.0, 20.0, 0.0);
        sim.world.radar_feedback = vec![
            RadarFeedback::UnderAttack {
                pos: at,
                kind: UnderAttackKind::Unit { harvester: true },
            },
            RadarFeedback::UnderAttack {
                pos: at,
                kind: UnderAttackKind::Structure {
                    eva_base: true,
                    eva_ally: false,
                },
            },
            RadarFeedback::Infiltration { pos: at },
            RadarFeedback::Eva {
                message: "UNITLOST",
            },
        ];
        let mut ui = radar_ui(&sim);
        ui.observe(&sim, 10);
        let labels: Vec<_> = ui.reactions.iter().filter_map(|(r, _)| r.message()).collect();
        assert_eq!(
            labels,
            [
                "RADAR:HarvesterUnderAttack",
                "RADAR:StructureUnderAttack",
                "RADAR:Infiltration"
            ]
        );
        // The base's line comes with its reaction; the callers' lines are listed by name.
        assert_eq!(ui.reactions[1].0.eva(), Some("BASEUNDERATTACK"));
        assert_eq!(RadarUi::eva_lines(&sim), ["UNITLOST"]);
    }

    #[test]
    fn losing_health_makes_no_event_the_logic_did_not_raise() {
        // The client no longer reads health: with nothing in the logic's log there is no reaction
        // and nothing to draw, whatever the objects do.
        let sim = sim_with_radar();
        let mut ui = radar_ui(&sim);
        ui.observe(&sim, 10);
        ui.observe(&sim, 11);
        assert!(ui.reactions.is_empty());
        assert!(ui.draw_events(&sim).is_empty());
    }

    #[test]
    fn the_radar_draws_the_logics_active_events_and_the_clients_own() {
        let mut sim = sim_with_radar();
        sim.world.radar.set_frame(100);
        sim.world
            .radar
            .create_event(&Coord3D::new(640.0, 320.0, 0.0), L::UnderAttack, 4.0);
        sim.world
            .radar
            .create_event(&Coord3D::new(10.0, 10.0, 0.0), L::Fake, 4.0);
        let mut ui = radar_ui(&sim);
        ui.radar.create_event(
            &Coord3D::new(0.0, 0.0, 0.0),
            RadarEventType::BeaconPulse,
            1.0,
            100,
        );
        let events = ui.draw_events(&sim);
        let kinds: Vec<_> = events.iter().map(|e| e.kind).collect();
        assert_eq!(
            kinds,
            [
                RadarEventType::UnderAttack,
                RadarEventType::Fake,
                RadarEventType::BeaconPulse
            ]
        );
        // The logic's event is the same one the client would have made: place, colours, frames.
        assert_eq!((events[0].radar_loc.x, events[0].radar_loc.y), (64, 32));
        assert_eq!((events[0].create_frame, events[0].die_frame), (100, 220));
        // The fake event is kept but not drawn.
        let size = ICoord2D { x: 128, y: 128 };
        assert!(event_marker(&events[1], 100, ICoord2D { x: 0, y: 0 }, size).is_none());
        assert!(event_marker(&events[0], 100, ICoord2D { x: 0, y: 0 }, size).is_some());
    }

    #[test]
    fn an_event_is_announced_the_first_time_it_is_drawn_and_not_again() {
        let mut sim = sim_with_radar();
        sim.world.radar.set_frame(100);
        sim.world
            .radar
            .create_event(&Coord3D::new(640.0, 320.0, 0.0), L::Infiltration, 4.0);
        sim.world
            .radar
            .create_event(&Coord3D::new(1.0, 1.0, 0.0), L::Fake, 4.0);
        sim.world
            .radar
            .create_event(&Coord3D::new(2.0, 2.0, 0.0), L::BeaconPulse, 4.0);
        let events: Vec<RadarEvent> = (0..MAX_RADAR_EVENTS)
            .map(|i| event_from_logic(&sim.world.radar.event(i).unwrap()))
            .collect();
        let mut seen = [None; MAX_RADAR_EVENTS];
        let mut out = Vec::new();
        RadarUi::announce(&events, &mut seen, &mut out);
        // One sound: not for the fake event, not for a beacon pulse (which has its own).
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, RadarReaction::EventDrawn);
        RadarUi::announce(&events, &mut seen, &mut out);
        assert_eq!(out.len(), 1);
        // A new event in the same slot is announced again.
        let mut again = events.clone();
        again[0].create_frame = 400;
        RadarUi::announce(&again, &mut seen, &mut out);
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn the_space_bar_goes_to_the_newest_last_event_of_the_logic_or_the_client() {
        let mut sim = sim_with_radar();
        assert_eq!(RadarUi::last_event_of(&sim, None), None);
        sim.world.radar.set_frame(100);
        sim.world
            .radar
            .create_event(&Coord3D::new(640.0, 320.0, 0.0), L::UnderAttack, 4.0);
        let mut ui = radar_ui(&sim);
        assert_eq!(
            ui.last_event_loc(&sim),
            Some(Coord3D::new(640.0, 320.0, 0.0))
        );
        // A client event made later is the newer; a beacon pulse is never the last.
        ui.radar.create_event(
            &Coord3D::new(5.0, 6.0, 0.0),
            RadarEventType::Information,
            4.0,
            150,
        );
        assert_eq!(ui.last_event_loc(&sim), Some(Coord3D::new(5.0, 6.0, 0.0)));
        ui.radar.create_event(
            &Coord3D::new(9.0, 9.0, 0.0),
            RadarEventType::BeaconPulse,
            4.0,
            200,
        );
        assert_eq!(ui.last_event_loc(&sim), Some(Coord3D::new(5.0, 6.0, 0.0)));
        // No radar window: the logic's event alone.
        assert_eq!(
            RadarUi::last_event_of(&sim, None),
            Some(Coord3D::new(640.0, 320.0, 0.0))
        );
    }

    #[test]
    fn a_marker_line_is_clipped_to_the_map_picture_and_blends_its_two_colours() {
        let mut out = Vec::new();
        let clip = (ICoord2D { x: 0, y: 0 }, ICoord2D { x: 10, y: 10 });
        RadarUi::line(
            &mut out,
            ICoord2D { x: -5, y: 5 },
            ICoord2D { x: 15, y: 5 },
            [255, 0, 0, 255],
            [0, 0, 255, 0],
            clip,
        );
        // 21 points on the line, the ones with x from 0 to 10 are inside.
        assert_eq!(out.len(), 11);
        let first = out[0].color;
        let last = out[10].color;
        assert!(first[0] > last[0] && first[2] < last[2] && first[3] > last[3]);
        assert!(out.iter().all(|q| q.rect[0] >= 0.0 && q.rect[0] <= 10.0));
    }
    #[test]
    fn stealth_feedback_becomes_reactions_with_the_units_own_eva_lines() {
        let mut sim = sim_with_radar();
        sim.world.radar_feedback = vec![
            RadarFeedback::StealthDiscovered {
                eva: Some("ENEMYBLACKLOTUSDETECTED"),
            },
            RadarFeedback::StealthNeutralized { eva: None },
        ];
        let mut ui = radar_ui(&sim);
        ui.observe(&sim, 10);
        let labels: Vec<_> = ui.reactions.iter().filter_map(|(r, _)| r.message()).collect();
        assert_eq!(
            labels,
            ["MESSAGE:StealthDiscovered", "MESSAGE:StealthNeutralized"]
        );
        assert_eq!(ui.reactions[0].0.eva(), Some("ENEMYBLACKLOTUSDETECTED"));
        assert_eq!(ui.reactions[1].0.eva(), None);
    }

    const UPGRADES: &str = "\
Upgrade Upgrade_Loud
  Type = PLAYER
  DisplayName = UPGRADE:Loud
  ResearchSound = LoudDone
  UnitSpecificSound = LoudSays
End
Upgrade Upgrade_Generic
  Type = PLAYER
  DisplayName = UPGRADE:Generic
End
Object Footman
  KindOf = INFANTRY HERO
  RadarPriority = UNIT
  Body = ActiveBody Tag_Body
    MaxHealth = 100
    InitialHealth = 100
  End
End
Object Grunt
  KindOf = INFANTRY
  RadarPriority = UNIT
  Body = ActiveBody Tag_Body
    MaxHealth = 100
    InitialHealth = 100
  End
End
Object Truck
  KindOf = VEHICLE TRANSPORT
  RadarPriority = UNIT
  Body = ActiveBody Tag_Body
    MaxHealth = 100
    InitialHealth = 100
  End
  Behavior = OpenContain Tag_Contain
    ContainMax = 3
    AllowInsideKindOf = INFANTRY
  End
End
";

    fn sim_with_rules() -> SimContext {
        use zh_common::ini::IniLoadType;
        let mut loader = zh_logic::gamelogic::game_engine::GameDataLoader::new();
        loader.load_bytes("radar.ini", UPGRADES.as_bytes(), IniLoadType::Overwrite);
        assert!(loader.report.failures.is_empty(), "{:?}", loader.report.failures);
        let mut sim = SimContext::new();
        sim.rules = loader.rules;
        sim.rules.global_data.partition_cell_size = 20.0;
        let extent = Region3D {
            lo: Coord3D::new(0.0, 0.0, 0.0),
            hi: Coord3D::new(1280.0, 1280.0, 40.0),
        };
        sim.init_partition(20.0, extent);
        sim.world.radar.configure_extent(&extent);
        sim
    }

    #[test]
    fn a_completed_upgrade_plays_its_research_sound_or_else_the_announcer() {
        use zh_common::types::ObjectId;
        let mut sim = sim_with_rules();
        let key = |sim: &SimContext, name: &str| {
            sim.rules
                .upgrade_center
                .lookup_upgrade(name, &sim.rules.name_keys)
                .map(|u| u.upgrade_name_key())
                .expect(name)
        };
        let (loud, generic) = (key(&sim, "Upgrade_Loud"), key(&sim, "Upgrade_Generic"));
        sim.world.radar_feedback = vec![
            RadarFeedback::UpgradeComplete {
                upgrade: loud,
                object: ObjectId(7),
            },
            RadarFeedback::UpgradeComplete {
                upgrade: generic,
                object: ObjectId(8),
            },
        ];
        // `TheAudio->isValidAudioEvent`: only the loud upgrade's sound is defined.
        let valid = |name: &str| name == "LoudDone";
        let lines = RadarUi::upgrade_feedback(&sim, &valid);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].display_name_label, "UPGRADE:Loud");
        assert_eq!(lines[0].object, ObjectId(7));
        assert_eq!(lines[0].sounds, ["LoudDone", "LoudSays"]);
        assert_eq!(lines[0].eva, None);
        // No valid research sound: the generic announcer line, and no unit specific sound.
        assert_eq!(lines[1].display_name_label, "UPGRADE:Generic");
        assert!(lines[1].sounds.is_empty());
        assert_eq!(lines[1].eva, Some("UPGRADECOMPLETE"));
        // The reactions leave it to the app.
        let mut ui = radar_ui(&sim);
        ui.observe(&sim, 10);
        assert!(ui.reactions.is_empty());
    }

    #[test]
    fn a_transport_with_a_hero_inside_is_a_hero_and_gets_the_reticle() {
        // `Object::isHero` is true for a container with a hero inside (`Object.cpp:2127`), and
        // `W3DRadar::drawIcons` marks the container's own radar object.
        use zh_common::types::TeamId;
        use zh_logic::sim::SimApi;
        let mut sim = sim_with_rules();
        let mine = TeamId(2);
        sim.world.team_players.insert(mine, 1);
        sim.world.player_default_teams.insert(1, mine);
        sim.world.local_player_index = 1;
        let spawn = |sim: &mut SimContext, name: &str, x: f32| {
            let id = sim.rules.thing_factory.find_template_id(name).expect(name);
            sim.spawn_object(id, mine, Coord3D::new(x, 640.0, 0.0), 0.0)
        };
        let loaded = spawn(&mut sim, "Truck", 640.0);
        let empty = spawn(&mut sim, "Truck", 100.0);
        let carries_grunt = spawn(&mut sim, "Truck", 200.0);
        let (hero, grunt) = (spawn(&mut sim, "Footman", 640.0), spawn(&mut sim, "Grunt", 200.0));
        sim.contain_add(loaded, hero);
        sim.contain_add(carries_grunt, grunt);
        assert!(sim.object_is_hero(loaded), "the hero inside makes the transport one");
        assert!(!sim.object_is_hero(empty));
        assert!(!sim.object_is_hero(carries_grunt), "an ordinary rider does not");
        let mut ui = radar_ui(&sim);
        ui.radar.map_extent = Region3D {
            lo: Coord3D::new(0.0, 0.0, 0.0),
            hi: Coord3D::new(1280.0, 1280.0, 40.0),
        };
        let rects = ui.hero_icon_rects(
            &sim,
            ICoord2D { x: 10, y: 20 },
            ICoord2D { x: 256, y: 256 },
            ICoord2D { x: 16, y: 16 },
        );
        // The transport's cell, as in the reticle test below (the rider shares it).
        assert!(rects.contains(&[138 - 7, 146 - 8, 138 - 7 + 16, 146 - 8 + 16]), "{rects:?}");
        assert!(rects.len() <= 2, "only the loaded transport and its hero: {rects:?}");
    }

    #[test]
    fn the_radar_marks_the_local_players_heroes_with_the_reticle() {
        use zh_common::types::TeamId;
        use zh_logic::sim::SimApi;
        let mut sim = sim_with_rules();
        let (mine, theirs) = (TeamId(2), TeamId(3));
        for (team, player) in [(mine, 1), (theirs, 2)] {
            sim.world.team_players.insert(team, player);
            sim.world.player_default_teams.insert(player, team);
        }
        sim.world.local_player_index = 1;
        let spawn = |sim: &mut SimContext, name: &str, team: TeamId, x: f32| {
            let id = sim.rules.thing_factory.find_template_id(name).expect(name);
            sim.spawn_object(id, team, Coord3D::new(x, 640.0, 0.0), 0.0)
        };
        let hero = spawn(&mut sim, "Footman", mine, 640.0);
        spawn(&mut sim, "Grunt", mine, 100.0);
        spawn(&mut sim, "Footman", theirs, 900.0);
        assert!(sim.object_is_hero(hero));
        let mut ui = radar_ui(&sim);
        // No terrain in this world: the radar's map is the extent the logic's radar has.
        ui.radar.map_extent = Region3D {
            lo: Coord3D::new(0.0, 0.0, 0.0),
            hi: Coord3D::new(1280.0, 1280.0, 40.0),
        };
        let (ul, size, icon) = (
            ICoord2D { x: 10, y: 20 },
            ICoord2D { x: 256, y: 256 },
            ICoord2D { x: 16, y: 16 },
        );
        // Cell (64, 64): pixel x 64 * 256 / 128 + 10 = 138 and y (127 - 64) * 2 + 20 = 146, the
        // icon centred on it (`drawHeroIcon` shifts by half the icon, one pixel less in x).
        assert_eq!(
            ui.hero_icon_rects(&sim, ul, size, icon),
            vec![[138 - 7, 146 - 8, 138 - 7 + 16, 146 - 8 + 16]]
        );
        // A hero that is dead is not on the radar.
        let mut dmg = zh_logic::combat::damage::DamageInfo::default();
        dmg.input.amount = 1000.0;
        sim.attempt_damage(hero, &mut dmg);
        assert!(ui.hero_icon_rects(&sim, ul, size, icon).is_empty());
    }
}
