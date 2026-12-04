//! Unit tests of `radar`, following the C++ text of `Radar.cpp` and `W3DRadar.cpp`.

use zh_common::math::{Coord3D, ICoord2D, RGBColor, Region3D};
use zh_common::types::{ObjectId, Real};

use crate::radar::*;

/// A square map of 1280 by 1280 units, flat at height 10 with a hill, a lake and a bridge.
struct Map {
    extent: Region3D,
    lake: bool,
    bridge: bool,
}

impl Map {
    fn new(width: Real, height: Real) -> Map {
        Map {
            extent: Region3D {
                lo: Coord3D {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                hi: Coord3D {
                    x: width,
                    y: height,
                    z: 40.0,
                },
            },
            lake: false,
            bridge: false,
        }
    }
}

impl RadarTerrain for Map {
    fn extent(&self) -> Region3D {
        self.extent
    }
    fn ground_height(&self, x: Real, _y: Real) -> Real {
        if x > 600.0 {
            30.0
        } else {
            10.0
        }
    }
    fn is_underwater(&self, x: Real, y: Real) -> Option<(Real, Real)> {
        (self.lake && x < 300.0 && y < 300.0).then_some((12.0, 4.0))
    }
    fn terrain_color_at(&self, _x: Real, _y: Real) -> RGBColor {
        RGBColor {
            red: 0.5,
            green: 0.5,
            blue: 0.5,
        }
    }
    fn working_bridge_at(&self, x: Real, y: Real) -> Option<(RGBColor, Real)> {
        (self.bridge && (900.0..1000.0).contains(&x) && y < 100.0).then_some((
            RGBColor {
                red: 1.0,
                green: 0.0,
                blue: 0.0,
            },
            20.0,
        ))
    }
    fn water_radar_color(&self) -> RGBColor {
        RGBColor {
            red: 0.0,
            green: 0.0,
            blue: 1.0,
        }
    }
}

fn loaded(map: &Map) -> Radar {
    let mut r = Radar::new();
    r.new_map(map);
    r
}

#[test]
fn new_map_sets_samples_and_mean_heights_over_every_second_cell() {
    let map = Map::new(1280.0, 640.0);
    let r = loaded(&map);
    assert_eq!((r.x_sample, r.y_sample), (10.0, 5.0));
    // x > 600 is 30 high: cells 61..127 (odd steps from 0) are 2 * i * 10 > 600 for i >= 31
    let mut hi = 0;
    let mut n = 0;
    for ix in 0..64 {
        n += 1;
        if (ix * 2) as f32 * 10.0 > 600.0 {
            hi += 1;
        }
    }
    let want = (hi as f32 * 30.0 + (n - hi) as f32 * 10.0) / n as f32;
    assert!(
        (r.terrain_average_z - want).abs() < 1e-3,
        "{} vs {want}",
        r.terrain_average_z
    );
    assert_eq!(r.water_average_z, 0.0, "no water samples: the sum over one");
    let mut lake = Map::new(1280.0, 640.0);
    lake.lake = true;
    let r = loaded(&lake);
    assert_eq!(r.water_average_z, 4.0);
}

#[test]
fn world_and_radar_cells_convert_with_clamping() {
    let r = loaded(&Map::new(1280.0, 640.0));
    assert_eq!(
        r.world_to_radar(&Coord3D {
            x: 25.0,
            y: 12.0,
            z: 0.0
        }),
        ICoord2D { x: 2, y: 2 }
    );
    assert_eq!(
        r.world_to_radar(&Coord3D {
            x: -5.0,
            y: 9999.0,
            z: 0.0
        }),
        ICoord2D { x: 0, y: 127 }
    );
    let w = r.radar_to_world_2d(ICoord2D { x: 200, y: -4 });
    assert_eq!((w.x, w.y), (127.0 * 10.0, 0.0));
    let w = r.radar_to_world(ICoord2D { x: 100, y: 3 }, &Map::new(1280.0, 640.0));
    assert_eq!((w.x, w.y, w.z), (1000.0, 15.0, 30.0));
}

#[test]
fn draw_positions_keep_the_aspect_of_a_wide_or_tall_map() {
    let r = loaded(&Map::new(1280.0, 640.0));
    // a wide map in a 200 by 200 window: full width, half the height, centred
    let (ul, lr) = r.find_draw_positions(0, 0, 200, 200);
    assert_eq!(
        (ul, lr),
        (ICoord2D { x: 0, y: 50 }, ICoord2D { x: 200, y: 150 })
    );
    let (ul, lr) = r.find_draw_positions(10, 20, 200, 200);
    assert_eq!(
        (ul, lr),
        (ICoord2D { x: 10, y: 70 }, ICoord2D { x: 210, y: 170 })
    );
    let tall = loaded(&Map::new(640.0, 1280.0));
    let (ul, lr) = tall.find_draw_positions(0, 0, 200, 200);
    assert_eq!(
        (ul, lr),
        (ICoord2D { x: 50, y: 0 }, ICoord2D { x: 150, y: 200 })
    );
}

#[test]
fn a_click_on_the_radar_picture_maps_to_a_cell_and_outside_does_not() {
    let r = loaded(&Map::new(1280.0, 640.0));
    let size = ICoord2D { x: 200, y: 200 };
    assert_eq!(
        r.local_pixel_to_radar(ICoord2D { x: 100, y: 10 }, size),
        None,
        "above the picture"
    );
    // the bottom edge of the picture is the bottom row of cells, row 0
    let cell = r
        .local_pixel_to_radar(ICoord2D { x: 0, y: 150 }, size)
        .unwrap();
    assert_eq!(cell, ICoord2D { x: 0, y: 0 });
    // the middle of the picture: (50 / 100) * 200 = 100 from the top, so (200 - 100) * 128 / 200
    let cell = r
        .local_pixel_to_radar(ICoord2D { x: 0, y: 100 }, size)
        .unwrap();
    assert_eq!(cell, ICoord2D { x: 0, y: 64 });
    let cell = r
        .local_pixel_to_radar(ICoord2D { x: 100, y: 100 }, size)
        .unwrap();
    assert_eq!(cell.x, 64);
    let tall = loaded(&Map::new(640.0, 1280.0));
    assert_eq!(
        tall.local_pixel_to_radar(ICoord2D { x: 10, y: 100 }, size),
        None
    );
    let cell = tall
        .local_pixel_to_radar(ICoord2D { x: 100, y: 0 }, size)
        .unwrap();
    assert_eq!(cell, ICoord2D { x: 64, y: 128 });
    // a screen pixel is relative to the window
    let map = Map::new(1280.0, 640.0);
    let world = r
        .screen_pixel_to_world(
            ICoord2D { x: 600, y: 300 },
            ICoord2D { x: 500, y: 200 },
            size,
            &map,
        )
        .unwrap();
    assert_eq!(world.x, 64.0 * 10.0);
}

#[test]
fn events_use_the_table_colours_fade_half_a_second_early_and_die() {
    let mut r = loaded(&Map::new(1280.0, 640.0));
    let at = Coord3D {
        x: 100.0,
        y: 100.0,
        z: 0.0,
    };
    r.create_event(&at, RadarEventType::UnderAttack, 4.0, 100);
    let e = r.events[0];
    assert!(e.active);
    assert_eq!((e.create_frame, e.die_frame, e.fade_frame), (100, 220, 205));
    assert_eq!(
        e.color1,
        RgbaInt {
            red: 255,
            green: 0,
            blue: 0,
            alpha: 255
        }
    );
    assert_eq!(e.radar_loc, ICoord2D { x: 10, y: 20 });
    assert_eq!(r.last_event_loc(), Some(at));
    r.update(220);
    assert!(r.events[0].active);
    r.update(221);
    assert!(!r.events[0].active);
    // a beacon pulse is not "the last event"
    let other = Coord3D {
        x: 5.0,
        y: 5.0,
        z: 0.0,
    };
    r.create_event(&other, RadarEventType::BeaconPulse, 4.0, 300);
    assert_eq!(r.last_event_loc(), Some(at));
    // the ring buffer wraps after 64 events
    for _ in 0..70 {
        r.create_event(&other, RadarEventType::Information, 1.0, 400);
    }
    assert_eq!(r.events[0].kind, RadarEventType::Information);
}

#[test]
fn player_events_darken_the_second_colour() {
    let mut r = loaded(&Map::new(1280.0, 640.0));
    r.create_player_event(
        0xff80_c840,
        &Coord3D::default(),
        RadarEventType::Information,
        4.0,
        1,
    );
    let e = r.events[0];
    assert_eq!(
        e.color1,
        RgbaInt {
            red: 0x80,
            green: 0xc8,
            blue: 0x40,
            alpha: 255
        }
    );
    // 128 - (int)(128 * 0.75) = 32
    assert_eq!(
        e.color2,
        RgbaInt {
            red: 32,
            green: 50,
            blue: 16,
            alpha: 255
        }
    );
}

#[test]
fn under_attack_events_are_suppressed_for_ten_seconds_anywhere() {
    let mut r = loaded(&Map::new(1280.0, 640.0));
    let here = Coord3D {
        x: 100.0,
        y: 100.0,
        z: 0.0,
    };
    let far = Coord3D {
        x: 1000.0,
        y: 600.0,
        z: 0.0,
    };
    let tank = AttackedObject {
        infantry_or_vehicle: true,
        ..Default::default()
    };
    assert_eq!(
        r.try_under_attack_event(&here, &tank, 100),
        UnderAttackReaction::Unit { harvester: false }
    );
    assert_eq!(
        r.try_under_attack_event(&here, &tank, 399),
        UnderAttackReaction::None
    );
    // far away is "close" for under attack warnings (PRESERVE_RADAR_WARNING_SUPPRESSION)
    assert_eq!(
        r.try_under_attack_event(&far, &tank, 399),
        UnderAttackReaction::None
    );
    assert_eq!(
        r.try_under_attack_event(&far, &tank, 400),
        UnderAttackReaction::Unit { harvester: false },
        "ten seconds later it goes through"
    );
    // other kinds are only suppressed near an event of their own kind
    assert!(r.try_event(RadarEventType::Construction, &here, 400));
    assert!(!r.try_event(
        RadarEventType::Construction,
        &Coord3D {
            x: 300.0,
            y: 100.0,
            z: 0.0
        },
        410
    ));
    assert!(r.try_event(RadarEventType::Construction, &far, 410));
    assert!(r.try_event(RadarEventType::Construction, &here, 700));
    assert!(!r.try_event(RadarEventType::Invalid, &here, 700));
}

#[test]
fn under_attack_reactions_depend_on_the_kind_of_object() {
    let mut r = loaded(&Map::new(1280.0, 640.0));
    let p = Coord3D::default();
    let harvester = AttackedObject {
        infantry_or_vehicle: true,
        harvester: true,
        ..Default::default()
    };
    assert_eq!(
        r.try_under_attack_event(&p, &harvester, 1),
        UnderAttackReaction::Unit { harvester: true }
    );
    let mine = AttackedObject {
        structure_for_victory: true,
        controlled_by_local: true,
        ..Default::default()
    };
    assert_eq!(
        r.try_under_attack_event(&p, &mine, 1000),
        UnderAttackReaction::Structure {
            eva_base: true,
            eva_ally: false
        }
    );
    let allied = AttackedObject {
        structure_for_victory: true,
        ally_of_viewed: true,
        ..Default::default()
    };
    assert_eq!(
        r.try_under_attack_event(&p, &allied, 2000),
        UnderAttackReaction::Structure {
            eva_base: false,
            eva_ally: true
        }
    );
    assert_eq!(
        r.try_under_attack_event(&p, &AttackedObject::default(), 3000),
        UnderAttackReaction::Other
    );
    assert!(!r.try_infiltration_event(&p, false, 5));
    assert!(r.try_infiltration_event(&p, true, 5));
    assert_eq!(r.events[4].kind, RadarEventType::Infiltration);
}

#[test]
fn queued_terrain_refresh_runs_after_three_seconds() {
    let mut r = loaded(&Map::new(1280.0, 640.0));
    assert!(!r.update(10));
    r.queue_terrain_refresh(100);
    assert!(!r.update(190));
    assert!(r.update(191));
    assert!(!r.update(300), "the queue is cleared by the refresh");
}

fn obj(id: i32, priority: RadarPriority) -> RadarObject {
    RadarObject {
        id: ObjectId(id),
        priority,
        color: 0,
    }
}

#[test]
fn objects_are_sorted_into_the_lists_by_priority() {
    let mut r = loaded(&Map::new(1280.0, 640.0));
    assert!(!r.add_object(obj(1, RadarPriority::NotOnRadar), true));
    assert!(!r.add_object(obj(2, RadarPriority::Invalid), true));
    assert!(r.add_object(obj(3, RadarPriority::Unit), true));
    assert!(r.add_object(obj(4, RadarPriority::Structure), true));
    assert!(r.add_object(obj(5, RadarPriority::Unit), true));
    assert!(r.add_object(obj(6, RadarPriority::LocalUnitOnly), true));
    assert!(r.add_object(obj(7, RadarPriority::Structure), false));
    let ids: Vec<i32> = r.local_objects.iter().map(|o| o.id.0).collect();
    // linkRadarObject puts a new object before the first one of the same priority
    assert_eq!(
        ids,
        vec![4, 5, 3, 6],
        "structures first; the newer of two units is ahead"
    );
    assert_eq!(r.objects.len(), 1);
    assert!(r.remove_object(ObjectId(3)));
    assert!(!r.remove_object(ObjectId(3)));
    assert!(r.remove_object(ObjectId(7)));
}

#[test]
fn what_the_radar_shows_of_an_object() {
    let base = RadarObjectView {
        temporarily_hidden: false,
        shrouded: false,
        priority: RadarPriority::Unit,
        controlled_by_local: false,
        local_player_active: true,
        enemy_of_viewed: false,
        stealthed: false,
        detected: false,
        disguised: false,
    };
    assert!(can_render_object(&base));
    assert!(!can_render_object(&RadarObjectView {
        shrouded: true,
        ..base
    }));
    assert!(!can_render_object(&RadarObjectView {
        temporarily_hidden: true,
        ..base
    }));
    let local_only = RadarObjectView {
        priority: RadarPriority::LocalUnitOnly,
        ..base
    };
    assert!(!can_render_object(&local_only));
    assert!(can_render_object(&RadarObjectView {
        controlled_by_local: true,
        ..local_only
    }));
    assert!(can_render_object(&RadarObjectView {
        local_player_active: false,
        ..local_only
    }));
    let stealth = RadarObjectView {
        enemy_of_viewed: true,
        stealthed: true,
        ..base
    };
    assert!(!can_render_object(&stealth));
    assert!(can_render_object(&RadarObjectView {
        detected: true,
        ..stealth
    }));
    assert!(can_render_object(&RadarObjectView {
        disguised: true,
        ..stealth
    }));
    assert!(can_render_object(&RadarObjectView {
        enemy_of_viewed: false,
        ..stealth
    }));
}

#[test]
fn height_shading_brightens_above_the_middle_and_darkens_below() {
    let grey = RGBColor {
        red: 0.5,
        green: 0.5,
        blue: 0.5,
    };
    let mut c = grey;
    // at the middle height nothing changes
    Radar::interpolate_color_for_height(&mut c, 20.0, 30.0, 20.0, 0.0);
    assert_eq!(c, grey);
    // at the top: all the way to 0.5 + 0.5 * 0.95
    let mut c = grey;
    Radar::interpolate_color_for_height(&mut c, 30.0, 30.0, 20.0, 0.0);
    assert!((c.red - 0.975).abs() < 1e-6);
    // at the bottom: 0.5 - 0.5 * 0.6
    let mut c = grey;
    Radar::interpolate_color_for_height(&mut c, 0.0, 30.0, 20.0, 0.0);
    assert!((c.red - 0.2).abs() < 1e-6);
    // beyond the range the colour clamps
    let mut c = RGBColor {
        red: 0.9,
        green: 0.9,
        blue: 0.9,
    };
    Radar::interpolate_color_for_height(&mut c, 300.0, 30.0, 20.0, 0.0);
    assert_eq!(c.red, 1.0);
    // equal heights are pulled apart so the division is safe
    let mut c = grey;
    Radar::interpolate_color_for_height(&mut c, 5.0, 5.0, 5.0, 5.0);
    assert!(c.red.is_finite());
}

fn channel(argb: u32, shift: u32) -> u32 {
    (argb >> shift) & 255
}

#[test]
fn terrain_grid_shades_land_water_and_bridges() {
    let mut map = Map::new(1280.0, 1280.0);
    map.lake = true;
    map.bridge = true;
    let r = loaded(&map);
    let grid = r.build_terrain_colors(&map);
    assert_eq!(grid.len(), 128 * 128);
    assert!(grid.iter().all(|&p| p >> 24 == 255));
    let at = |x: usize, y: usize| grid[y * 128 + x];
    // the middle of the lake (cell 10, 10 is world 100,100) is blue and dark: no red, no green
    assert_eq!(channel(at(10, 10), 16), 0);
    assert_eq!(channel(at(10, 10), 8), 0);
    assert!(channel(at(10, 10), 0) > 0);
    // dry land on the plain (x < 600): ground 10 against average and the extent: a darker grey
    let plain = at(50, 50);
    assert_eq!(channel(plain, 16), channel(plain, 8));
    assert!(
        channel(plain, 16) < 128,
        "below the middle height of the extent is darker"
    );
    // the hill (x > 600, ground 30) is brighter than the plain
    assert!(channel(at(100, 50), 16) > channel(plain, 16));
    // a bridge cell (x 900..1000 is cells 90..100, y < 100 is cells 0..10) is red
    let bridge = at(95, 5);
    assert!(channel(bridge, 16) > channel(bridge, 8) + 20);
    // without the bridge the same cell is grey
    let mut flat = Map::new(1280.0, 1280.0);
    flat.lake = true;
    let grid2 = loaded(&flat).build_terrain_colors(&flat);
    assert_eq!(
        channel(grid2[5 * 128 + 95], 16),
        channel(grid2[5 * 128 + 95], 8)
    );
}

// ---------------------------------------------------------------- the logic's events

fn drawn_event(kind: RadarEventType, create: u32, at: ICoord2D) -> RadarEvent {
    let (color1, color2) = event_colors(kind).expect("a colour");
    RadarEvent {
        kind,
        active: true,
        create_frame: create,
        die_frame: create + 120,
        fade_frame: create + 105,
        color1,
        color2,
        world_loc: Coord3D::default(),
        radar_loc: at,
        sound_played: false,
    }
}

#[test]
fn an_event_the_logic_raised_is_the_same_event_the_client_draws() {
    use zh_logic::player::radar::{Radar as LogicRadar, RadarEventType as L};
    let mut logic = LogicRadar::new();
    logic.configure_extent(&Region3D {
        lo: Coord3D::new(0.0, 0.0, 0.0),
        hi: Coord3D::new(1280.0, 1280.0, 40.0),
    });
    logic.set_frame(100);
    logic.create_event(&Coord3D::new(640.0, 320.0, 0.0), L::UnderAttack, 4.0);
    let e = event_from_logic(&logic.event(0).expect("event"));
    assert_eq!(e.kind, RadarEventType::UnderAttack);
    assert!(e.active);
    assert_eq!((e.create_frame, e.die_frame, e.fade_frame), (100, 220, 205));
    assert_eq!((e.radar_loc.x, e.radar_loc.y), (64, 32));
    // The table's two reds, as the client's own events have them.
    assert_eq!(
        (e.color1, e.color2),
        event_colors(RadarEventType::UnderAttack).unwrap()
    );
    assert_eq!(e.world_loc, Coord3D::new(640.0, 320.0, 0.0));
}

#[test]
fn an_event_marker_is_a_triangle_that_shrinks_to_six_and_turns() {
    let ul = ICoord2D { x: 10, y: 20 };
    let size = ICoord2D { x: 128, y: 128 };
    let e = drawn_event(RadarEventType::UnderAttack, 100, ICoord2D { x: 64, y: 64 });
    // At birth: radius width / 2 = 64, the first corner at angle 0 (to the right).
    let m = event_marker(&e, 100, ul, size).expect("drawn");
    assert_eq!(m[0].from, ICoord2D { x: 10 + 128, y: 20 + 63 });
    assert_eq!(m[2].to, m[0].from);
    assert_eq!(m[0].to, m[1].from);
    assert_eq!(m[1].to, m[2].from);
    // Corner two is 120 degrees on: left of the centre by half the radius.
    assert!((m[1].from.x - 10 - 32).abs() <= 1, "got {:?}", m[1].from);
    // The distance of a corner from the centre (pixel 74, 83) goes from 64 down to 6.
    let radius = |frame| {
        let m = event_marker(&e, frame, ul, size).expect("drawn");
        let (dx, dy) = ((m[0].from.x - 74) as f32, (m[0].from.y - 83) as f32);
        (dx * dx + dy * dy).sqrt() // determinism-ok: a test measures a drawn distance
    };
    assert!((radius(100) - 64.0).abs() < 1.5);
    assert!((radius(122) - 32.0).abs() < 2.0, "got {}", radius(122));
    assert!((radius(160) - 6.0).abs() < 1.5, "got {}", radius(160));
    assert!((radius(200) - 6.0).abs() < 1.5);
}

#[test]
fn an_event_marker_fades_over_its_last_half_second_and_only_while_active() {
    let ul = ICoord2D { x: 0, y: 0 };
    let size = ICoord2D { x: 128, y: 128 };
    let mut e = drawn_event(RadarEventType::UnderAttack, 100, ICoord2D { x: 64, y: 64 });
    let at = |e: &RadarEvent, f| event_marker(e, f, ul, size).expect("drawn")[0];
    assert_eq!(at(&e, 100).from_color, [255, 0, 0, 255]);
    assert_eq!(at(&e, 100).to_color, [255, 128, 128, 255]);
    // Nothing is lost until the fade frame; then it goes linearly to nothing at the die frame.
    assert_eq!(at(&e, 205).from_color[3], 255);
    assert_eq!(at(&e, 212).from_color[3], (255.0f32 * (1.0 - 7.0 / 15.0)) as u8);
    assert_eq!(at(&e, 220).from_color[3], 0);
    // The fake event and an event that went inactive are not drawn.
    e.active = false;
    assert!(event_marker(&e, 150, ul, size).is_none());
    let fake = drawn_event(RadarEventType::Fake, 100, ICoord2D { x: 64, y: 64 });
    assert!(event_marker(&fake, 100, ul, size).is_none());
}

#[test]
fn a_beacon_pulse_is_a_tenth_the_size_and_turns_the_other_way() {
    let ul = ICoord2D { x: 0, y: 0 };
    let size = ICoord2D { x: 128, y: 128 };
    let at = ICoord2D { x: 64, y: 64 };
    let generic = drawn_event(RadarEventType::Information, 0, at);
    let beacon = drawn_event(RadarEventType::BeaconPulse, 0, at);
    // New: radius 64 against 12 (128 / 10, truncated).
    let g = event_marker(&generic, 0, ul, size).unwrap();
    let b = event_marker(&beacon, 0, ul, size).unwrap();
    assert_eq!(g[0].from.x - 64, 64);
    assert_eq!(b[0].from.x - 64, 12);
    // A quarter turn on, the two corners of the same index are on opposite sides of the
    // horizontal axis.
    let g = event_marker(&generic, 11, ul, size).unwrap();
    let b = event_marker(&beacon, 11, ul, size).unwrap();
    assert!((g[0].from.y - 63) * (b[0].from.y - 63) < 0);
}

#[test]
fn each_reaction_names_its_message_and_announcer_line() {
    let unit = RadarReaction::UnderAttack(UnderAttackReaction::Unit { harvester: false });
    let harvester = RadarReaction::UnderAttack(UnderAttackReaction::Unit { harvester: true });
    let own_base = RadarReaction::UnderAttack(UnderAttackReaction::Structure {
        eva_base: true,
        eva_ally: false,
    });
    let ally_base = RadarReaction::UnderAttack(UnderAttackReaction::Structure {
        eva_base: false,
        eva_ally: true,
    });
    let other = RadarReaction::UnderAttack(UnderAttackReaction::Other);
    assert_eq!(unit.message(), Some("RADAR:UnitUnderAttack"));
    assert_eq!(harvester.message(), Some("RADAR:HarvesterUnderAttack"));
    assert_eq!(own_base.message(), Some("RADAR:StructureUnderAttack"));
    assert_eq!(other.message(), Some("RADAR:UnderAttack"));
    assert_eq!(RadarReaction::Infiltration.message(), Some("RADAR:Infiltration"));
    assert_eq!(RadarReaction::EventDrawn.message(), None);
    // Only a base has a line: ours, or an ally's.
    assert_eq!(own_base.eva(), Some("BASEUNDERATTACK"));
    assert_eq!(ally_base.eva(), Some("ALLYUNDERATTACK"));
    for r in [unit, harvester, other, RadarReaction::Infiltration] {
        assert_eq!(r.eva(), None);
    }
}

#[test]
fn the_last_event_to_jump_to_is_the_newer_of_the_logics_and_the_clients() {
    let (a, b) = (Coord3D::new(1.0, 2.0, 0.0), Coord3D::new(3.0, 4.0, 0.0));
    assert_eq!(newest_event_loc(None, None), None);
    assert_eq!(newest_event_loc(Some((5, a)), None), Some(a));
    assert_eq!(newest_event_loc(None, Some((5, b))), Some(b));
    assert_eq!(newest_event_loc(Some((9, a)), Some((5, b))), Some(a));
    assert_eq!(newest_event_loc(Some((5, a)), Some((9, b))), Some(b));
}

#[test]
fn the_hero_reticle_is_centred_on_the_objects_cell_and_stands_one_pixel_to_the_right() {
    // `W3DRadar::drawHeroIcon`: 1280 by 1280 units on 128 cells, 10 units a cell; a 256 pixel
    // picture (two pixels a cell) at (100, 50); a 20 by 12 icon.
    let radar = loaded(&Map::new(1280.0, 1280.0));
    let (ul, size, icon) = (
        ICoord2D { x: 100, y: 50 },
        ICoord2D { x: 256, y: 256 },
        ICoord2D { x: 20, y: 12 },
    );
    // Cell (64, 32): x pixel 64 * 256 / 128 + 100 = 228, y pixel (127 - 32) * 2 + 50 = 240.
    let r = radar.hero_icon_rect(&Coord3D::new(645.0, 325.0, 0.0), ul, size, icon);
    assert_eq!(r, [228 - 9, 240 - 6, 228 - 9 + 20, 240 - 6 + 12]);
    // The south west corner is the bottom left of the picture, the cell above the last row.
    let r = radar.hero_icon_rect(&Coord3D::new(0.0, 0.0, 0.0), ul, size, icon);
    assert_eq!(r[0], 100 - 9);
    assert_eq!(r[1], 127 * 2 + 50 - 6);
    // The north east cell is the top right.
    let r = radar.hero_icon_rect(&Coord3D::new(1279.0, 1279.0, 0.0), ul, size, icon);
    assert_eq!(r[0], 127 * 2 + 100 - 9);
    assert_eq!(r[1], 50 - 6);
}
