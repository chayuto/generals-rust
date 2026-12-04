//! The client side of `Radar` (slice U4 of `docs/CLIENT_ARCHITECTURE_PLAN.md`): the radar
//! events ("under attack", infiltration, construction and the others) with their rate limit
//! and fading, the map-to-radar and pixel-to-world transforms, the object lists sorted by
//! priority, what `W3DRadar` shows of an object, and the minimap terrain colour grid.
//!
//! Reference: `vendor/GeneralsX/Core/GameEngine/Source/Common/System/Radar.cpp` and
//! `vendor/GeneralsX/Core/GameEngineDevice/Source/W3DDevice/Common/System/W3DRadar.cpp`
//! (`buildTerrainTexture`, `interpolateColorForHeight`, `canRenderObject`).
//!
//! The terrain, its water and its bridges are asked through [`RadarTerrain`]; the colour of a
//! terrain cell (`TheTerrainVisual->getTerrainColorAt`, the average of the blended texture) is the
//! host's, because it reads the terrain textures. Drawing the texture, the view box and the
//! shroud overlay is `zh_render` work.
//!
//! No packet. Unit tests follow the C++ text (`radar_tests.rs`).

use zh_common::math::{Coord3D, ICoord2D, RGBColor, Region3D};
use zh_common::types::{Int, ObjectId, Real, UnsignedInt};

/// `RADAR_CELL_WIDTH` and `RADAR_CELL_HEIGHT`.
pub const RADAR_CELL_WIDTH: Int = 128;
pub const RADAR_CELL_HEIGHT: Int = 128;
/// `MAX_RADAR_EVENTS`.
pub const MAX_RADAR_EVENTS: usize = 64;
/// `LOGICFRAMES_PER_SECOND`.
const FPS: UnsignedInt = 30;
/// `RADAR_QUEUE_TERRAIN_REFRESH_DELAY`: three seconds of frames.
pub const RADAR_QUEUE_TERRAIN_REFRESH_DELAY: Real = 30.0 * 3.0;
/// `PRESERVE_RADAR_WARNING_SUPPRESSION` (`GameDefines.h`).
const PRESERVE_RADAR_WARNING_SUPPRESSION: bool = true;

/// `RadarEventType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RadarEventType {
    #[default]
    Invalid,
    Construction,
    Upgrade,
    UnderAttack,
    Information,
    BeaconPulse,
    Infiltration,
    BattlePlan,
    StealthDiscovered,
    StealthNeutralized,
    Fake,
}

/// `RadarPriorityType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum RadarPriority {
    #[default]
    Invalid,
    NotOnRadar,
    Structure,
    Unit,
    LocalUnitOnly,
}

/// `RGBAColorInt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RgbaInt {
    pub red: Int,
    pub green: Int,
    pub blue: Int,
    pub alpha: Int,
}

const fn c(red: Int, green: Int, blue: Int, alpha: Int) -> RgbaInt {
    RgbaInt {
        red,
        green,
        blue,
        alpha,
    }
}

/// `radarColorLookupTable`.
pub fn event_colors(event: RadarEventType) -> Option<(RgbaInt, RgbaInt)> {
    use RadarEventType as E;
    Some(match event {
        E::Construction => (c(128, 128, 255, 255), c(128, 255, 255, 255)),
        E::Upgrade => (c(128, 0, 64, 255), c(255, 185, 220, 255)),
        E::UnderAttack => (c(255, 0, 0, 255), c(255, 128, 128, 255)),
        E::Information => (c(255, 255, 0, 255), c(255, 255, 128, 255)),
        E::BeaconPulse => (c(255, 255, 0, 255), c(255, 255, 128, 255)),
        E::Infiltration => (c(0, 255, 255, 255), c(128, 255, 255, 255)),
        E::BattlePlan => (c(255, 255, 255, 255), c(255, 255, 255, 255)),
        E::StealthDiscovered | E::StealthNeutralized => (c(0, 255, 0, 255), c(0, 128, 0, 255)),
        E::Fake => (c(0, 0, 0, 0), c(0, 0, 0, 0)),
        E::Invalid => return None,
    })
}

/// `RadarEvent`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RadarEvent {
    pub kind: RadarEventType,
    pub active: bool,
    pub create_frame: UnsignedInt,
    pub die_frame: UnsignedInt,
    pub fade_frame: UnsignedInt,
    pub color1: RgbaInt,
    pub color2: RgbaInt,
    pub world_loc: Coord3D,
    pub radar_loc: ICoord2D,
    pub sound_played: bool,
}

/// What the radar asks of the terrain (`TheTerrainLogic`, `TheTerrainVisual`,
/// `TheWaterTransparency`).
pub trait RadarTerrain {
    /// `TerrainLogic::getExtent`.
    fn extent(&self) -> Region3D;
    /// `TerrainLogic::getGroundHeight`.
    fn ground_height(&self, x: Real, y: Real) -> Real;
    /// `TerrainLogic::isUnderwater`: the water height and the ground height below it.
    fn is_underwater(&self, x: Real, y: Real) -> Option<(Real, Real)>;
    /// `TheTerrainVisual->getTerrainColorAt`.
    fn terrain_color_at(&self, x: Real, y: Real) -> RGBColor;
    /// A bridge that stands (not rubble) over the point: its radar colour and the mean height
    /// of its four corners.
    fn working_bridge_at(&self, _x: Real, _y: Real) -> Option<(RGBColor, Real)> {
        None
    }
    /// `TheWaterTransparency->m_radarColor`.
    fn water_radar_color(&self) -> RGBColor;
}

/// What `canRenderObject` and the lists ask of an object.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RadarObjectView {
    /// `RadarObject::isTemporarilyHidden`.
    pub temporarily_hidden: bool,
    /// `getShroudedStatus(localPlayerIndex) > OBJECTSHROUD_PARTIAL_CLEAR`.
    pub shrouded: bool,
    pub priority: RadarPriority,
    /// `getControllingPlayer() == localPlayer`.
    pub controlled_by_local: bool,
    /// `localPlayer->isPlayerActive()`.
    pub local_player_active: bool,
    /// `getCurrentlyViewedPlayerRelationship(team) == ENEMIES`.
    pub enemy_of_viewed: bool,
    /// `OBJECT_STATUS_STEALTHED`, `..._DETECTED` and `..._DISGUISED`.
    pub stealthed: bool,
    pub detected: bool,
    pub disguised: bool,
}

/// `W3DRadar::canRenderObject`.
pub fn can_render_object(o: &RadarObjectView) -> bool {
    if o.temporarily_hidden || o.shrouded {
        return false;
    }
    if o.priority == RadarPriority::LocalUnitOnly && !o.controlled_by_local && o.local_player_active
    {
        return false;
    }
    if o.enemy_of_viewed && o.stealthed && !o.detected && !o.disguised {
        return false;
    }
    true
}

/// `Radar::isPriorityVisible`.
pub fn is_priority_visible(p: RadarPriority) -> bool {
    !matches!(p, RadarPriority::Invalid | RadarPriority::NotOnRadar)
}

/// One entry of a radar object list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RadarObject {
    pub id: ObjectId,
    pub priority: RadarPriority,
    /// `RadarObject::getColor` (ARGB).
    pub color: u32,
}

/// What reaction the host gives an under attack event (messages, sound and EVA lines).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnderAttackReaction {
    /// The event was rejected (a recent one is close).
    None,
    /// An infantry or vehicle: the message `RADAR:HarvesterUnderAttack` or `RADAR:UnitUnderAttack`.
    Unit { harvester: bool },
    /// A victory structure: `RADAR:StructureUnderAttack`, and an EVA line when it is ours
    /// (`EVA_BaseUnderAttack`) or an ally's (`EVA_AllyUnderAttack`).
    Structure { eva_base: bool, eva_ally: bool },
    /// Anything else: `RADAR:UnderAttack`.
    Other,
}

/// The facts `tryUnderAttackEvent` branches on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AttackedObject {
    pub infantry_or_vehicle: bool,
    pub harvester: bool,
    pub structure_for_victory: bool,
    pub controlled_by_local: bool,
    /// The observed or local player is allied with the object's team.
    pub ally_of_viewed: bool,
}

/// `Radar`.
#[derive(Debug, Clone)]
pub struct Radar {
    pub map_extent: Region3D,
    pub x_sample: Real,
    pub y_sample: Real,
    pub terrain_average_z: Real,
    pub water_average_z: Real,
    pub events: [RadarEvent; MAX_RADAR_EVENTS],
    next_free_event: usize,
    last_event: Option<usize>,
    pub queue_terrain_refresh_frame: UnsignedInt,
    /// Objects the local player controls, and all the others, sorted by priority.
    pub local_objects: Vec<RadarObject>,
    pub objects: Vec<RadarObject>,
}

impl Default for Radar {
    fn default() -> Self {
        Self::new()
    }
}

impl Radar {
    pub fn new() -> Self {
        Self {
            map_extent: Region3D::default(),
            x_sample: 1.0,
            y_sample: 1.0,
            terrain_average_z: 0.0,
            water_average_z: 0.0,
            events: [RadarEvent::default(); MAX_RADAR_EVENTS],
            next_free_event: 0,
            last_event: None,
            queue_terrain_refresh_frame: 0,
            local_objects: Vec::new(),
            objects: Vec::new(),
        }
    }

    /// `Radar::clearAllEvents`.
    pub fn clear_all_events(&mut self) {
        self.next_free_event = 0;
        self.last_event = None;
        self.events = [RadarEvent::default(); MAX_RADAR_EVENTS];
    }

    /// `Radar::reset`.
    pub fn reset(&mut self) {
        self.local_objects.clear();
        self.objects.clear();
        self.clear_all_events();
    }

    /// `Radar::update`: events past their die frame go inactive; a queued terrain refresh runs
    /// after its delay (the return value).
    pub fn update(&mut self, frame: UnsignedInt) -> bool {
        for e in &mut self.events {
            if e.active && e.create_frame != 0 && frame > e.die_frame {
                e.active = false;
            }
        }
        if self.queue_terrain_refresh_frame != 0
            && frame.wrapping_sub(self.queue_terrain_refresh_frame) as Real
                > RADAR_QUEUE_TERRAIN_REFRESH_DELAY
        {
            self.queue_terrain_refresh_frame = 0;
            return true;
        }
        false
    }

    /// `Radar::queueTerrainRefresh`.
    pub fn queue_terrain_refresh(&mut self, frame: UnsignedInt) {
        self.queue_terrain_refresh_frame = frame;
    }

    /// `Radar::newMap`: the extent, the sample sizes and the mean heights of land and water
    /// (every second cell in each direction).
    pub fn new_map(&mut self, terrain: &dyn RadarTerrain) {
        self.reset();
        self.map_extent = terrain.extent();
        self.x_sample = self.map_extent.width() / RADAR_CELL_WIDTH as f32;
        self.y_sample = self.map_extent.height() / RADAR_CELL_HEIGHT as f32;
        let (mut terrain_samples, mut water_samples) = (0, 0);
        self.terrain_average_z = 0.0;
        self.water_average_z = 0.0;
        let mut wy = 0.0f32;
        let mut y = 0;
        while y < RADAR_CELL_HEIGHT {
            let mut wx = 0.0f32;
            let mut x = 0;
            while x < RADAR_CELL_WIDTH {
                match terrain.is_underwater(wx, wy) {
                    Some((_, z)) => {
                        self.water_average_z += z;
                        water_samples += 1;
                    }
                    None => {
                        self.terrain_average_z += terrain.ground_height(wx, wy);
                        terrain_samples += 1;
                    }
                }
                x += 2;
                wx += 2.0 * self.x_sample;
            }
            y += 2;
            wy += 2.0 * self.y_sample;
        }
        self.terrain_average_z /= terrain_samples.max(1) as f32;
        self.water_average_z /= water_samples.max(1) as f32;
    }

    // ------------------------------------------------------------------ transforms

    /// `Radar::radarToWorld2D`.
    pub fn radar_to_world_2d(&self, radar: ICoord2D) -> Coord3D {
        let x = radar.x.clamp(0, RADAR_CELL_WIDTH - 1);
        let y = radar.y.clamp(0, RADAR_CELL_HEIGHT - 1);
        Coord3D {
            x: x as f32 * self.x_sample,
            y: y as f32 * self.y_sample,
            z: 0.0,
        }
    }

    /// `Radar::radarToWorld`: the point on the terrain.
    pub fn radar_to_world(&self, radar: ICoord2D, terrain: &dyn RadarTerrain) -> Coord3D {
        let mut w = self.radar_to_world_2d(radar);
        w.z = terrain.ground_height(w.x, w.y);
        w
    }

    /// `Radar::worldToRadar`.
    pub fn world_to_radar(&self, world: &Coord3D) -> ICoord2D {
        ICoord2D {
            x: ((world.x / self.x_sample) as Int).clamp(0, RADAR_CELL_WIDTH - 1),
            y: ((world.y / self.y_sample) as Int).clamp(0, RADAR_CELL_HEIGHT - 1),
        }
    }

    /// `Radar::findDrawPositions`: the corners of the map inside a `width` by `height` area,
    /// keeping the aspect ratio of the map.
    pub fn find_draw_positions(
        &self,
        start_x: Int,
        start_y: Int,
        width: Int,
        height: Int,
    ) -> (ICoord2D, ICoord2D) {
        let ratio_width = self.map_extent.width() / (width as f32 * 1.0);
        let ratio_height = self.map_extent.height() / (height as f32 * 1.0);
        let (mut ul, mut lr) = (ICoord2D::default(), ICoord2D::default());
        if ratio_width >= ratio_height {
            let rx = self.map_extent.width() / ratio_width;
            let ry = self.map_extent.height() / ratio_width;
            ul.x = 0;
            ul.y = ((height as f32 - ry) / 2.0) as Int;
            lr.x = rx as Int;
            lr.y = height - ul.y;
        } else {
            let rx = self.map_extent.width() / ratio_height;
            let ry = self.map_extent.height() / ratio_height;
            ul.x = ((width as f32 - rx) / 2.0) as Int;
            ul.y = 0;
            lr.x = width - ul.x;
            lr.y = ry as Int;
        }
        ul.x += start_x;
        ul.y += start_y;
        lr.x += start_x;
        lr.y += start_y;
        (ul, lr)
    }

    /// `W3DRadar::drawHeroIcon`: the rectangle (left, top, right, bottom, in pixels) the hero
    /// reticle of `icon` pixels covers for an object at `pos`, over the map's picture whose upper
    /// left corner is `ul` and whose size is `size`. `radarToPixel` turns the cell into a pixel (the
    /// y axis upside down), and the icon is centred on it, one pixel to the right.
    pub fn hero_icon_rect(
        &self,
        pos: &Coord3D,
        ul: ICoord2D,
        size: ICoord2D,
        icon: ICoord2D,
    ) -> [Int; 4] {
        let cell_x = (pos.x / (self.map_extent.width() / RADAR_CELL_WIDTH as Real)) as Int;
        let cell_y = (pos.y / (self.map_extent.height() / RADAR_CELL_HEIGHT as Real)) as Int;
        // `radarToPixel` adds the corner to the float before it truncates.
        let x = ((cell_x.wrapping_mul(size.x)) as f32 / RADAR_CELL_WIDTH as f32 + ul.x as f32) as Int;
        let y = ((RADAR_CELL_HEIGHT as f32 - 1.0 - cell_y as f32) * size.y as f32
            / RADAR_CELL_HEIGHT as f32
            + ul.y as f32) as Int;
        let (x, y) = (x - (icon.x / 2 - 1), y - icon.y / 2);
        [x, y, x + icon.x, y + icon.y]
    }

    /// `Radar::localPixelToRadar`: a pixel of the radar window (`size`) to the logical radar
    /// cell; `None` outside the map's picture.
    pub fn local_pixel_to_radar(&self, pixel: ICoord2D, size: ICoord2D) -> Option<ICoord2D> {
        let (ul, lr) = self.find_draw_positions(0, 0, size.x, size.y);
        let scaled_width = lr.x - ul.x;
        let scaled_height = lr.y - ul.y;
        if pixel.x < ul.x || pixel.x > lr.x || pixel.y < ul.y || pixel.y > lr.y {
            return None;
        }
        let mut radar = ICoord2D::default();
        if scaled_width >= scaled_height {
            radar.x = (pixel.x - ul.x) * RADAR_CELL_WIDTH / scaled_width;
            radar.y = (((pixel.y - ul.y) as f32 / scaled_height as f32) * size.y as f32) as Int;
            radar.y = (size.y - radar.y) * RADAR_CELL_HEIGHT / size.y;
        } else {
            radar.x = (((pixel.x - ul.x) as f32 / scaled_width as f32) * size.x as f32) as Int;
            radar.x = radar.x * RADAR_CELL_WIDTH / size.x;
            radar.y = (size.y - pixel.y) * RADAR_CELL_HEIGHT / size.y;
        }
        Some(radar)
    }

    /// `Radar::screenPixelToWorld`: a screen position over the radar window (at `window_pos`,
    /// of `window_size`) to the world.
    pub fn screen_pixel_to_world(
        &self,
        pixel: ICoord2D,
        window_pos: ICoord2D,
        window_size: ICoord2D,
        terrain: &dyn RadarTerrain,
    ) -> Option<Coord3D> {
        let local = ICoord2D {
            x: pixel.x - window_pos.x,
            y: pixel.y - window_pos.y,
        };
        let radar = self.local_pixel_to_radar(local, window_size)?;
        Some(self.radar_to_world(radar, terrain))
    }

    // ------------------------------------------------------------------ events

    /// `Radar::createEvent` (`seconds_to_live` is 4 by default).
    pub fn create_event(
        &mut self,
        world: &Coord3D,
        kind: RadarEventType,
        seconds_to_live: Real,
        frame: UnsignedInt,
    ) {
        let (c1, c2) = event_colors(kind).unwrap_or((c(255, 255, 255, 255), c(255, 255, 255, 255)));
        self.internal_create_event(world, kind, seconds_to_live, c1, c2, frame);
    }

    /// `Radar::createPlayerEvent`: the colours come from the player colour (`argb`).
    pub fn create_player_event(
        &mut self,
        argb: u32,
        world: &Coord3D,
        kind: RadarEventType,
        seconds_to_live: Real,
        frame: UnsignedInt,
    ) {
        let c1 = RgbaInt {
            red: ((argb >> 16) & 255) as Int,
            green: ((argb >> 8) & 255) as Int,
            blue: (argb & 255) as Int,
            alpha: (argb >> 24) as Int,
        };
        let dark_scale = 0.75f32;
        let dim = |v: Int| (v - (v as f32 * dark_scale) as Int).max(0);
        let c2 = RgbaInt {
            red: dim(c1.red),
            green: dim(c1.green),
            blue: dim(c1.blue),
            alpha: c1.alpha,
        };
        self.internal_create_event(world, kind, seconds_to_live, c1, c2, frame);
    }

    /// `Radar::internalCreateEvent`.
    fn internal_create_event(
        &mut self,
        world: &Coord3D,
        kind: RadarEventType,
        seconds_to_live: Real,
        color1: RgbaInt,
        color2: RgbaInt,
        frame: UnsignedInt,
    ) {
        let seconds_before_die_to_fade = 0.5f32;
        let radar = self.world_to_radar(world);
        let die = (frame as f32 + FPS as f32 * seconds_to_live) as UnsignedInt;
        let i = self.next_free_event;
        self.events[i] = RadarEvent {
            kind,
            active: true,
            create_frame: frame,
            die_frame: die,
            fade_frame: (die as f32 - FPS as f32 * seconds_before_die_to_fade) as UnsignedInt,
            color1,
            color2,
            world_loc: *world,
            radar_loc: radar,
            sound_played: false,
        };
        if kind != RadarEventType::BeaconPulse {
            self.last_event = Some(i);
        }
        self.next_free_event += 1;
        if self.next_free_event >= MAX_RADAR_EVENTS {
            self.next_free_event = 0;
        }
    }

    /// The create frame and place of the last event, for [`newest_event_loc`].
    pub fn last_event(&self) -> Option<(UnsignedInt, Coord3D)> {
        self.last_event
            .map(|i| (self.events[i].create_frame, self.events[i].world_loc))
    }

    /// `Radar::getLastEventLoc`.
    pub fn last_event_loc(&self) -> Option<Coord3D> {
        self.last_event.map(|i| self.events[i].world_loc)
    }

    /// `Radar::tryEvent`: an event of the same kind close to a recent one (ten seconds, 250
    /// units; every under attack event counts as close) is refused.
    pub fn try_event(&mut self, kind: RadarEventType, pos: &Coord3D, frame: UnsignedInt) -> bool {
        if kind == RadarEventType::Invalid {
            return false;
        }
        let close_enough_distance_sq = 250.0f32 * 250.0;
        let frames_between_events = FPS * 10;
        for e in &self.events {
            if e.kind == kind {
                let (dx, dy) = (e.world_loc.x - pos.x, e.world_loc.y - pos.y);
                let dist_squared = dx * dx + dy * dy;
                let mut is_close = dist_squared <= close_enough_distance_sq;
                if PRESERVE_RADAR_WARNING_SUPPRESSION {
                    is_close |= kind == RadarEventType::UnderAttack;
                }
                if is_close && frame.wrapping_sub(e.create_frame) < frames_between_events {
                    return false;
                }
            }
        }
        self.create_event(pos, kind, 4.0, frame);
        true
    }

    /// `Radar::tryUnderAttackEvent`: whether an event was made and what the host tells the
    /// player (`triggerRadarAttackGlow` when it was made).
    pub fn try_under_attack_event(
        &mut self,
        pos: &Coord3D,
        obj: &AttackedObject,
        frame: UnsignedInt,
    ) -> UnderAttackReaction {
        if !self.try_event(RadarEventType::UnderAttack, pos, frame) {
            return UnderAttackReaction::None;
        }
        if obj.infantry_or_vehicle {
            UnderAttackReaction::Unit {
                harvester: obj.harvester,
            }
        } else if obj.structure_for_victory {
            UnderAttackReaction::Structure {
                eva_base: obj.controlled_by_local,
                eva_ally: !obj.controlled_by_local && obj.ally_of_viewed,
            }
        } else {
            UnderAttackReaction::Other
        }
    }

    /// `Radar::tryInfiltrationEvent`: only for an object of the viewed player.
    pub fn try_infiltration_event(
        &mut self,
        pos: &Coord3D,
        controlled_by_viewed: bool,
        frame: UnsignedInt,
    ) -> bool {
        if !controlled_by_viewed {
            return false;
        }
        self.create_event(pos, RadarEventType::Infiltration, 4.0, frame);
        true
    }

    // ------------------------------------------------------------------ object lists

    /// `Radar::addObject`; `local` is `isLocallyControlled`. False when the priority hides it.
    pub fn add_object(&mut self, obj: RadarObject, local: bool) -> bool {
        if !is_priority_visible(obj.priority) {
            return false;
        }
        let list = if local {
            &mut self.local_objects
        } else {
            &mut self.objects
        };
        Self::link_radar_object(obj, list);
        true
    }

    /// `Radar::linkRadarObject`: the list stays sorted by priority, a new object after the ones of
    /// its own priority except where the walk meets the first entry of equal or higher
    /// priority behind a lower one.
    fn link_radar_object(new_obj: RadarObject, list: &mut Vec<RadarObject>) {
        if list.is_empty() {
            list.push(new_obj);
            return;
        }
        let new_priority = new_obj.priority;
        let mut prev_priority = RadarPriority::Invalid;
        for i in 0..list.len() {
            let curr_priority = list[i].priority;
            if (i == 0 || prev_priority < new_priority) && curr_priority >= new_priority {
                list.insert(i, new_obj);
                return;
            } else if i + 1 == list.len() {
                list.push(new_obj);
                return;
            }
            prev_priority = curr_priority;
        }
    }

    /// `Radar::removeObject`.
    pub fn remove_object(&mut self, id: ObjectId) -> bool {
        for list in [&mut self.local_objects, &mut self.objects] {
            if let Some(at) = list.iter().position(|o| o.id == id) {
                list.remove(at);
                return true;
            }
        }
        false
    }

    // ------------------------------------------------------------------ terrain colours

    /// `W3DRadar::buildTerrainTexture`: the 128 by 128 ARGB colours of the minimap terrain, row by
    /// row. A cell is the mean of its 3 by 3 neighbourhood of height-shaded terrain colours (or of
    /// water colours when the cell is under water and not under a standing bridge).
    pub fn build_terrain_colors(&self, terrain: &dyn RadarTerrain) -> Vec<u32> {
        let (w, h) = (RADAR_CELL_WIDTH, RADAR_CELL_HEIGHT);
        let water_color = terrain.water_radar_color();
        let mut out = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                let world = self.radar_to_world_2d(ICoord2D { x, y });
                let bridge = terrain.working_bridge_at(world.x, world.y);
                let under = if bridge.is_none() {
                    terrain.is_underwater(world.x, world.y)
                } else {
                    None
                };
                let mut sum = RGBColor::default();
                let mut samples = 0;
                if let Some((water_z, _)) = under {
                    for j in (y - 1)..=(y + 1) {
                        if !(0..h).contains(&j) {
                            continue;
                        }
                        for i in (x - 1)..=(x + 1) {
                            if !(0..w).contains(&i) {
                                continue;
                            }
                            let p = self.radar_to_world_2d(ICoord2D { x: i, y: j });
                            if let Some((_, underwater_z)) = terrain.is_underwater(p.x, p.y) {
                                let mut color = water_color;
                                Self::interpolate_color_for_height(
                                    &mut color,
                                    underwater_z,
                                    water_z,
                                    water_z,
                                    self.map_extent.lo.z,
                                );
                                sum.red += color.red;
                                sum.green += color.green;
                                sum.blue += color.blue;
                                samples += 1;
                            }
                        }
                    }
                } else {
                    for j in (y - 1)..=(y + 1) {
                        if !(0..h).contains(&j) {
                            continue;
                        }
                        for i in (x - 1)..=(x + 1) {
                            if !(0..w).contains(&i) {
                                continue;
                            }
                            let p = self.radar_to_world(ICoord2D { x: i, y: j }, terrain);
                            let mut color;
                            if let Some((bridge_color, bridge_height)) = bridge {
                                color = bridge_color;
                                Self::interpolate_color_for_height(
                                    &mut color,
                                    bridge_height,
                                    self.terrain_average_z,
                                    self.map_extent.hi.z,
                                    self.map_extent.lo.z,
                                );
                            } else {
                                color = terrain.terrain_color_at(p.x, p.y);
                                Self::interpolate_color_for_height(
                                    &mut color,
                                    p.z,
                                    self.terrain_average_z,
                                    self.map_extent.hi.z,
                                    self.map_extent.lo.z,
                                );
                            }
                            sum.red += color.red;
                            sum.green += color.green;
                            sum.blue += color.blue;
                            samples += 1;
                        }
                    }
                }
                let n = samples.max(1) as f32;
                let (r, g, b) = (sum.red / n, sum.green / n, sum.blue / n);
                out.push(
                    0xff00_0000
                        | (((r * 255.0) as u32 & 255) << 16)
                        | (((g * 255.0) as u32 & 255) << 8)
                        | ((b * 255.0) as u32 & 255),
                );
            }
        }
        out
    }

    /// `W3DRadar::interpolateColorForHeight`: brighter above the middle height, darker below.
    pub fn interpolate_color_for_height(
        color: &mut RGBColor,
        height: Real,
        mut hi_z: Real,
        mid_z: Real,
        mut lo_z: Real,
    ) {
        let how_bright = 0.95f32;
        let how_dark = 0.60f32;
        if hi_z == mid_z {
            hi_z = mid_z + 0.1;
        }
        if mid_z == lo_z {
            lo_z = mid_z - 0.1;
        }
        if hi_z == lo_z {
            hi_z = lo_z + 0.2;
        }
        let (t, target);
        if height >= mid_z {
            t = (height - mid_z) / (hi_z - mid_z);
            target = RGBColor {
                red: color.red + (1.0 - color.red) * how_bright,
                green: color.green + (1.0 - color.green) * how_bright,
                blue: color.blue + (1.0 - color.blue) * how_bright,
            };
        } else {
            t = (mid_z - height) / (mid_z - lo_z);
            target = RGBColor {
                red: color.red + (0.0 - color.red) * how_dark,
                green: color.green + (0.0 - color.green) * how_dark,
                blue: color.blue + (0.0 - color.blue) * how_dark,
            };
        }
        color.red = (color.red + (target.red - color.red) * t).clamp(0.0, 1.0);
        color.green = (color.green + (target.green - color.green) * t).clamp(0.0, 1.0);
        color.blue = (color.blue + (target.blue - color.blue) * t).clamp(0.0, 1.0);
    }
}

// ------------------------------------------------------------------ what the logic's events tell

/// What a radar event tells the player beside its marker: the in game message, the sound and the
/// announcer's line (`Radar::tryUnderAttackEvent`, `tryInfiltrationEvent`, and `drawEvents`'s
/// `RadarEvent` sound).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RadarReaction {
    /// `tryUnderAttackEvent` made an event.
    UnderAttack(UnderAttackReaction),
    /// `tryInfiltrationEvent` made an event.
    Infiltration,
    /// `W3DRadar::drawEvents` plays `RadarEvent` the first time it draws an event.
    EventDrawn,
    /// `StealthDetectorUpdate` revealed an enemy to the local player: the discovered sound,
    /// `MESSAGE:StealthDiscovered` and the unit's `EnemyDetectionEvaEvent`.
    StealthDiscovered { eva: Option<&'static str> },
    /// An enemy detector revealed the local player's unit: the neutralized sound,
    /// `MESSAGE:StealthNeutralized` and the unit's `OwnDetectionEvaEvent`.
    StealthNeutralized { eva: Option<&'static str> },
}

impl RadarReaction {
    /// The `TheInGameUI->message` label of the reaction.
    pub fn message(&self) -> Option<&'static str> {
        match self {
            RadarReaction::UnderAttack(UnderAttackReaction::None) => None,
            RadarReaction::UnderAttack(UnderAttackReaction::Unit { harvester: true }) => {
                Some("RADAR:HarvesterUnderAttack")
            }
            RadarReaction::UnderAttack(UnderAttackReaction::Unit { harvester: false }) => {
                Some("RADAR:UnitUnderAttack")
            }
            RadarReaction::UnderAttack(UnderAttackReaction::Structure { .. }) => {
                Some("RADAR:StructureUnderAttack")
            }
            RadarReaction::UnderAttack(UnderAttackReaction::Other) => Some("RADAR:UnderAttack"),
            RadarReaction::Infiltration => Some("RADAR:Infiltration"),
            RadarReaction::EventDrawn => None,
            RadarReaction::StealthDiscovered { .. } => Some("MESSAGE:StealthDiscovered"),
            RadarReaction::StealthNeutralized { .. } => Some("MESSAGE:StealthNeutralized"),
        }
    }

    /// The announcer's `Eva.ini` event (`TheEva->setShouldPlay`) of the reaction.
    pub fn eva(&self) -> Option<&'static str> {
        match self {
            RadarReaction::UnderAttack(UnderAttackReaction::Structure { eva_base: true, .. }) => {
                Some("BASEUNDERATTACK")
            }
            RadarReaction::UnderAttack(UnderAttackReaction::Structure {
                eva_ally: true, ..
            }) => Some("ALLYUNDERATTACK"),
            RadarReaction::StealthDiscovered { eva } | RadarReaction::StealthNeutralized { eva } => *eva,
            _ => None,
        }
    }
}

impl From<zh_logic::sim::UnderAttackKind> for UnderAttackReaction {
    fn from(kind: zh_logic::sim::UnderAttackKind) -> Self {
        use zh_logic::sim::UnderAttackKind as K;
        match kind {
            K::Unit { harvester } => UnderAttackReaction::Unit { harvester },
            K::Structure { eva_base, eva_ally } => {
                UnderAttackReaction::Structure { eva_base, eva_ally }
            }
            K::Other => UnderAttackReaction::Other,
        }
    }
}

/// A radar event the logic raised, as the client draws it (the same list `W3DRadar` walks).
pub fn event_from_logic(e: &zh_logic::player::radar::RadarEvent) -> RadarEvent {
    let color = |c: zh_common::math::RGBAColorInt| RgbaInt {
        red: c.red as Int,
        green: c.green as Int,
        blue: c.blue as Int,
        alpha: c.alpha as Int,
    };
    use zh_logic::player::radar::RadarEventType as L;
    RadarEvent {
        kind: match e.event_type {
            L::Invalid => RadarEventType::Invalid,
            L::Construction => RadarEventType::Construction,
            L::Upgrade => RadarEventType::Upgrade,
            L::UnderAttack => RadarEventType::UnderAttack,
            L::Information => RadarEventType::Information,
            L::BeaconPulse => RadarEventType::BeaconPulse,
            L::Infiltration => RadarEventType::Infiltration,
            L::BattlePlan => RadarEventType::BattlePlan,
            L::StealthDiscovered => RadarEventType::StealthDiscovered,
            L::StealthNeutralized => RadarEventType::StealthNeutralized,
            L::Fake => RadarEventType::Fake,
        },
        active: e.active != 0,
        create_frame: e.create_frame,
        die_frame: e.die_frame,
        fade_frame: e.fade_frame,
        color1: color(e.color1),
        color2: color(e.color2),
        world_loc: e.world_loc,
        radar_loc: e.radar_loc,
        sound_played: e.sound_played != 0,
    }
}

/// The place of the newer of two last events (`Radar::getLastEventLoc` of one list; the logic's
/// and the client's events are two lists here, each with its last event's create frame and
/// place). The client's wins a tie.
pub fn newest_event_loc(
    logic: Option<(UnsignedInt, Coord3D)>,
    client: Option<(UnsignedInt, Coord3D)>,
) -> Option<Coord3D> {
    match (logic, client) {
        (Some(l), Some(c)) => Some(if l.0 > c.0 { l.1 } else { c.1 }),
        (Some(l), None) => Some(l.1),
        (None, Some(c)) => Some(c.1),
        (None, None) => None,
    }
}

/// One line of an event's marker, in pixels, with its colour (RGBA bytes) at each end
/// (`TheDisplay->drawLine(start, end, 1, startColor, endColor)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventLine {
    pub from: ICoord2D,
    pub to: ICoord2D,
    pub from_color: [u8; 4],
    pub to_color: [u8; 4],
}

/// `W3DRadar::drawSingleGenericEvent` and `drawSingleBeaconEvent`: the three sides of the
/// triangle an event is drawn as at logic frame `frame`, in a radar area whose upper left pixel is
/// `ul` and whose size is `size` (`radarToPixel`). The triangle is largest when the event is new,
/// shrinks to a least size over one and a half seconds and turns as it does (the other way for a
/// beacon, which is a tenth of the size); its colours fade to nothing over the last half second.
/// `None` for an event that is not drawn (inactive, or the fake one).
pub fn event_marker(
    e: &RadarEvent,
    frame: UnsignedInt,
    ul: ICoord2D,
    size: ICoord2D,
) -> Option<[EventLine; 3]> {
    use zh_common::math::{gm_cosf, gm_sinf, PI};
    if !e.active || e.kind == RadarEventType::Fake || e.kind == RadarEventType::Invalid {
        return None;
    }
    let beacon = e.kind == RadarEventType::BeaconPulse;
    let width = size.x as Real;
    let max_event_size = if beacon { width / 10.0 } else { width / 2.0 };
    let min_event_size = 6;
    let time_to_small = FPS as Real * 1.5;
    let total_angles_to_spin = 2.0 * PI;
    let frame_diff = frame.wrapping_sub(e.create_frame) as Real;
    let event_size = ((max_event_size * (1.0 - frame_diff / time_to_small)) as Int)
        .max(min_event_size) as Real;
    let spin = total_angles_to_spin * (frame_diff / time_to_small);
    let add_angle = if beacon { -spin } else { spin };
    let corner = |angle: Real| ICoord2D {
        x: ((gm_cosf(angle) * event_size) + e.radar_loc.x as Real) as Int,
        y: ((gm_sinf(angle) * event_size) + e.radar_loc.y as Real) as Int,
    };
    let to_pixel = |p: ICoord2D| ICoord2D {
        x: ((p.x as Real * size.x as Real / RADAR_CELL_WIDTH as Real) + ul.x as Real) as Int,
        y: (((RADAR_CELL_HEIGHT as Real - 1.0 - p.y as Real) * size.y as Real
            / RADAR_CELL_HEIGHT as Real)
            + ul.y as Real) as Int,
    };
    let tri = [
        to_pixel(corner(0.0 - add_angle)),
        to_pixel(corner(2.0 * PI / 3.0 - add_angle)),
        to_pixel(corner(-2.0 * PI / 3.0 - add_angle)),
    ];
    let fade = |c: RgbaInt| -> [u8; 4] {
        let mut a = c.alpha as Real;
        if frame > e.fade_frame {
            let span = e.die_frame.wrapping_sub(e.fade_frame).max(1) as Real;
            a *= 1.0 - frame.wrapping_sub(e.fade_frame) as Real / span;
        }
        [c.red as u8, c.green as u8, c.blue as u8, a.clamp(0.0, 255.0) as u8]
    };
    let (start, end) = (fade(e.color1), fade(e.color2));
    let line = |from: ICoord2D, to: ICoord2D| EventLine {
        from,
        to,
        from_color: start,
        to_color: end,
    };
    Some([line(tri[0], tri[1]), line(tri[1], tri[2]), line(tri[2], tri[0])])
}
