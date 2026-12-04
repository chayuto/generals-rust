//! Unit tests of `in_game_ui`, following the C++ text of `InGameUI.cpp`.

use zh_common::math::{Coord3D, ICoord2D};
use zh_common::types::{DrawableId, ObjectId};
use zh_logic::object::weapon_set::WeaponSlotType;
use zh_logic::rules::command_button::GuiCommandType;
use zh_logic::rules::kind_of::KindOfType;

use crate::control_bar::{opt, ControlBar};
use crate::in_game_ui::*;
use crate::select_xlat::kind_bit;

#[test]
fn messages_stack_newest_first_alternate_colours_and_fade_out() {
    let mut ui = InGameUi::new(InGameUiConfig {
        message_color1: make_color(255, 0, 0, 255),
        message_color2: make_color(0, 255, 0, 255),
        message_delay_ms: 1000,
        ..Default::default()
    });
    ui.message("one", 10);
    ui.message("two", 11);
    ui.message("three", 12);
    assert_eq!(ui.messages[0].text, "three");
    assert_eq!(ui.messages[2].text, "one");
    assert_eq!(
        ui.messages[0].color, ui.config.message_color1,
        "colours alternate"
    );
    assert_eq!(ui.messages[1].color, ui.config.message_color2);
    assert_eq!(ui.messages[2].color, ui.config.message_color1);
    // a coloured message uses its colour for both
    ui.add_message_text("red", Some(0x00ff_0000), 12);
    assert_eq!(ui.messages[0].color, make_color(255, 0, 0, 255));
    // 1000 ms is 30 frames; a message older than that loses age * 0.01 of alpha per update
    ui.update_messages(12 + 30);
    assert_eq!(color_components(ui.messages[0].color).3, 255);
    ui.update_messages(12 + 31);
    assert_eq!(
        color_components(ui.messages[0].color).3,
        255,
        "31 * 0.01 truncates to 0"
    );
    ui.update_messages(12 + 100);
    assert_eq!(color_components(ui.messages[0].color).3, 254);
    // more than six messages push the oldest out
    for i in 0..8 {
        ui.message(&format!("m{i}"), 200 + i);
    }
    assert_eq!(ui.messages[5].text, "m2");
    // once the alpha reaches zero the message is gone
    ui.messages[0].color = make_color(1, 2, 3, 1);
    ui.messages[0].timestamp = 0;
    ui.update_messages(1000);
    assert!(!ui.messages[0].shown && ui.messages[0].text.is_empty());
}

#[test]
fn military_caption_types_a_letter_at_a_time_and_fades() {
    let mut ui = InGameUi::new(InGameUiConfig {
        military_caption_speed: 2,
        military_caption_delay_ms: 300,
        ..Default::default()
    });
    assert!(!ui.start_military_subtitle("", 1000, 1));
    assert!(ui.start_military_subtitle("ab\ncd", 1000, 100));
    assert_eq!(ui.tooltips_disabled_until, Some(130));
    // the first letter waits 300 ms = 9 frames
    assert!(!ui.update_military_subtitle(105, false));
    assert!(ui.update_military_subtitle(110, false));
    assert_eq!(ui.military_subtitle.as_ref().unwrap().lines, vec!["a"]);
    assert!(!ui.update_military_subtitle(111, false));
    assert!(ui.update_military_subtitle(113, false));
    // a newline starts the next line and waits again
    assert!(!ui.update_military_subtitle(116, false));
    let s = ui.military_subtitle.as_ref().unwrap();
    assert_eq!(s.lines, vec!["ab".to_string(), String::new()]);
    assert_eq!(s.current_line, 1);
    assert!(ui.update_military_subtitle(126, false));
    assert!(!ui.update_military_subtitle(128, false));
    assert!(ui.update_military_subtitle(129, false));
    assert_eq!(
        ui.military_subtitle.as_ref().unwrap().lines,
        vec!["ab", "cd"]
    );
    // after the lifetime the colour fades 0.1 alpha per frame over and the caption goes
    ui.update_military_subtitle(131, false);
    assert_eq!(
        color_components(ui.military_subtitle.as_ref().unwrap().color).3,
        255
    );
    ui.update_military_subtitle(130 + 2561, false);
    assert!(ui.military_subtitle.is_none());
    assert_eq!(ui.tooltips_disabled_until, None);
}

#[test]
fn floating_text_waits_a_frame_then_vanishes_after_its_timeout() {
    let mut ui = InGameUi::new(InGameUiConfig {
        floating_text_timeout: 10,
        floating_text_move_vanish_rate: 20.0,
        ..Default::default()
    });
    let pos = Coord3D {
        x: 1.0,
        y: 2.0,
        z: 3.0,
    };
    ui.add_floating_text("old", pos, make_color(1, 2, 3, 100), 5, true);
    ui.add_floating_text("new", pos, make_color(1, 2, 3, 200), 6, true);
    ui.add_floating_text("none", pos, 0, 6, false);
    assert_eq!(ui.floating_text.len(), 2);
    assert_eq!(ui.floating_text[0].text, "new", "push_front");
    assert_eq!(ui.floating_text[0].frame_timeout, 16);
    ui.update_floating_text(7);
    assert_eq!(
        ui.floating_text[0].frame_count, 0,
        "the first call only records the frame"
    );
    ui.update_floating_text(7);
    ui.update_floating_text(8);
    assert_eq!(ui.floating_text[0].frame_count, 1, "once per logic frame");
    // old times out at 15: at 17 the alpha falls 2 * 20 = 40
    ui.update_floating_text(17);
    assert_eq!(color_components(ui.floating_text[1].color).3, 60);
    ui.update_floating_text(19);
    assert_eq!(
        ui.floating_text.len(),
        1,
        "the old text is gone at alpha zero"
    );
    assert_eq!(ui.floating_text[0].text, "new");
}

#[test]
fn superweapon_list_add_remove_and_team_change() {
    let mut ui = InGameUi::default();
    let id = ObjectId(5);
    ui.add_superweapon(1, "SuperweaponNeutronMissile", id, false, 7, false);
    ui.add_superweapon(1, "SuperweaponNeutronMissile", id, false, 7, false);
    assert_eq!(
        ui.superweapons[1]["SuperweaponNeutronMissile"].len(),
        1,
        "a second add is ignored"
    );
    ui.object_changed_team(
        id,
        &[("SuperweaponNeutronMissile".into(), false, false)],
        1,
        2,
        false,
    );
    assert!(ui
        .find_superweapon(1, "SuperweaponNeutronMissile", id)
        .is_none());
    assert!(ui
        .find_superweapon(2, "SuperweaponNeutronMissile", id)
        .is_some());
    assert!(
        ui.superweapons[1].is_empty(),
        "the empty list leaves the map"
    );
    // an unknown object only gets a timer when it appears on frame zero
    ui.object_changed_team(ObjectId(6), &[("P".into(), false, false)], 0, 3, false);
    assert!(ui.superweapons[3].is_empty());
    ui.object_changed_team(ObjectId(6), &[("P".into(), false, false)], 0, 3, true);
    assert!(ui.find_superweapon(3, "P", ObjectId(6)).is_some());
    ui.set_object_superweapon_hidden_by_script(id, true);
    assert!(
        ui.find_superweapon(2, "SuperweaponNeutronMissile", id)
            .unwrap()
            .hidden_by_script
    );
    assert!(ui.remove_superweapon(2, "SuperweaponNeutronMissile", id));
    assert!(!ui.remove_superweapon(2, "SuperweaponNeutronMissile", id));
}

fn status(ready_frame: u32, is_ready: bool) -> impl Fn(ObjectId, &str) -> SuperweaponStatus {
    move |_, _| SuperweaponStatus {
        exists: true,
        under_construction: false,
        has_module: true,
        is_ready,
        ready_frame,
    }
}

#[test]
fn superweapon_countdown_text_and_ready_eva_once() {
    let mut ui = InGameUi::default();
    let id = ObjectId(5);
    let name = "SuperweaponNeutronMissile";
    ui.add_superweapon(1, name, id, false, 0, false);
    assert!(
        ui.update_superweapons(0, &status(500, false)).is_empty(),
        "nothing on frame zero"
    );
    // 105 frames away at 30 per second: 3 s
    assert!(ui.update_superweapons(10, &status(115, false)).is_empty());
    let info = ui.find_superweapon(1, name, id).unwrap();
    assert_eq!(info.timestamp, 3);
    assert_eq!(info.time, "0:03");
    ui.update_superweapons(11, &status(11 + 1900, false));
    assert_eq!(ui.find_superweapon(1, name, id).unwrap().time, "1:03");
    let ev = ui.update_superweapons(12, &status(12, true));
    assert_eq!(
        ev,
        vec![SuperweaponEvent::ReadyEva {
            player_index: 1,
            power: name.into(),
            id
        }]
    );
    assert!(
        ui.update_superweapons(13, &status(12, true)).is_empty(),
        "the line plays once"
    );
    assert_eq!(ui.find_superweapon(1, name, id).unwrap().time, "0:00");
    // charging again re-arms the line
    ui.update_superweapons(14, &status(5000, false));
    assert_eq!(ui.update_superweapons(15, &status(15, true)).len(), 1);
}

#[test]
fn named_timers_format_countdowns_and_counters() {
    let mut ui = InGameUi::default();
    ui.add_named_timer("T", "Reinforcements", true);
    ui.add_named_timer("C", "Kills", false);
    ui.update_named_timers(1, &|n| if n == "T" { 30 * 65 } else { 7 });
    assert_eq!(ui.named_timers["T"].line, "Reinforcements 1:05");
    assert_eq!(ui.named_timers["C"].line, "Kills 7");
    ui.update_named_timers(2, &|n| if n == "T" { 30 * 59 } else { 7 });
    assert_eq!(ui.named_timers["T"].line, "Reinforcements 0:59");
    ui.update_named_timers(3, &|_| 30 * 5);
    assert_eq!(
        ui.named_timers["T"].line, "Reinforcements 0:05",
        "single digit seconds get a zero"
    );
    ui.show_named_timer_display(false);
    ui.update_named_timers(4, &|_| 0);
    assert_eq!(ui.named_timers["T"].line, "Reinforcements 0:05");
    ui.remove_named_timer("T");
    assert!(!ui.named_timers.contains_key("T"));
}

#[test]
fn a_countdown_at_zero_takes_the_ready_font_and_flashes() {
    let mut ui = InGameUi::default();
    ui.config.named_timer_flash_duration = 15.0;
    ui.add_named_timer("T", "Wave", true);
    ui.add_named_timer("C", "Kills", false);
    ui.update_named_timers(1, &|n| if n == "T" { 30 * 5 } else { 0 });
    let t = &ui.named_timers["T"];
    assert!(!t.ready_font && !t.flash_now);
    // The counter is no countdown: it never takes the ready font nor flashes.
    assert!(!ui.named_timers["C"].ready_font && !ui.named_timers["C"].flash_now);
    // At zero: the ready font and `0:00`; the first toggle (the flag starts true) gives the
    // flash colour once 15 frames have passed since frame 0.
    ui.update_named_timers(10, &|_| 0);
    assert_eq!(ui.named_timers["T"].line, "Wave 0:00");
    assert!(ui.named_timers["T"].ready_font);
    assert!(!ui.named_timers["T"].flash_now, "frame 10 < 0 + 15");
    ui.update_named_timers(15, &|_| 0);
    assert!(ui.named_timers["T"].flash_now);
    assert_eq!(
        ui.named_timer_color(&ui.named_timers["T"]),
        ui.config.named_timer_flash_color
    );
    ui.update_named_timers(20, &|_| 0);
    assert!(ui.named_timers["T"].flash_now, "held until frame 30");
    ui.update_named_timers(30, &|_| 0);
    assert!(!ui.named_timers["T"].flash_now);
    assert_eq!(
        ui.named_timer_color(&ui.named_timers["T"]),
        ui.config.named_timer_normal_color
    );
    // Restarted: back to the normal font.
    ui.update_named_timers(31, &|_| 30 * 9);
    assert!(!ui.named_timers["T"].ready_font);
    assert_eq!(ui.named_timers["T"].line, "Wave 0:09");
}

#[test]
fn selection_list_keeps_the_newest_first_and_marks_the_bar_dirty() {
    let mut ui = InGameUi::default();
    let mut bar = ControlBar::new();
    let tank = kind_bit(KindOfType::Vehicle);
    ui.select_drawable(&mut bar, DrawableId(1), tank, 5);
    ui.select_drawable(&mut bar, DrawableId(2), tank, 6);
    ui.select_drawable(&mut bar, DrawableId(2), tank, 7);
    assert_eq!(ui.selected_drawables(), &[DrawableId(2), DrawableId(1)]);
    assert_eq!(ui.frame_selection_changed, 6);
    assert!(bar.ui_dirty);
    bar.ui_dirty = false;
    assert!(ui.deselect_all_drawables(&mut bar, 9));
    assert!(bar.ui_dirty);
    assert_eq!(ui.select_count(), 0);
    assert!(
        !ui.deselect_all_drawables(&mut bar, 10),
        "nothing to destroy the second time"
    );
}

#[test]
fn solo_nexus_needs_exactly_one_mob_nexus_among_ignored_members() {
    let mut ui = InGameUi::default();
    let mut bar = ControlBar::new();
    let nexus = kind_bit(KindOfType::MobNexus);
    let member = kind_bit(KindOfType::IgnoredInGui);
    let tank = kind_bit(KindOfType::Vehicle);
    ui.select_drawable(&mut bar, DrawableId(1), member, 1);
    ui.select_drawable(&mut bar, DrawableId(2), member, 1);
    ui.select_drawable(&mut bar, DrawableId(3), nexus, 1);
    assert_eq!(ui.solo_nexus(), Some(DrawableId(3)));
    // a second nexus, or a normal unit, ends it
    ui.select_drawable(&mut bar, DrawableId(4), nexus, 1);
    assert_eq!(ui.solo_nexus(), None);
    ui.deselect_drawable(&mut bar, DrawableId(4), 2);
    assert_eq!(ui.solo_nexus(), Some(DrawableId(3)));
    ui.select_drawable(&mut bar, DrawableId(5), tank, 3);
    assert_eq!(ui.solo_nexus(), None);
}

fn target_button(options: u32) -> GuiCommandInfo {
    GuiCommandInfo {
        button: 3,
        command: GuiCommandType::SpecialPower,
        options,
        radius_cursor_type: 9,
        special_power: Some(4),
        weapon_slot: WeaponSlotType::Primary,
    }
}

#[test]
fn gui_command_sets_the_mouse_mode_cursor_and_radius_cursor() {
    let mut ui = InGameUi::default();
    ui.set_gui_command(Some(target_button(opt::NEED_TARGET_POS)), false);
    assert_eq!(ui.mouse_mode, MouseMode::GuiCommand);
    assert_eq!(ui.radius_cursor.map(|r| r.cursor_type), Some(9));
    assert_eq!(ui.cursor, cursor::ARROW);
    assert_eq!(
        ui.gui_command_view().map(|v| v.command),
        Some(GuiCommandType::SpecialPower)
    );
    // a context-mode command shows no radius
    ui.set_gui_command(
        Some(target_button(
            opt::NEED_TARGET_POS | opt::CONTEXTMODE_COMMAND,
        )),
        false,
    );
    assert!(ui.radius_cursor.is_none());
    // a command that needs no target is refused
    ui.set_gui_command(Some(target_button(0)), false);
    assert_eq!(ui.mouse_mode, MouseMode::Default);
    assert!(ui.gui_command().is_none());
    // a replay changes nothing
    ui.set_gui_command(Some(target_button(opt::NEED_TARGET_POS)), false);
    ui.set_gui_command(None, true);
    assert!(ui.gui_command().is_some());
    ui.set_gui_command(None, false);
    assert_eq!(ui.mouse_mode, MouseMode::Default);
}

#[test]
fn cursor_remembers_the_gui_command_cursor_but_not_arrow_or_scroll() {
    let mut ui = InGameUi::default();
    ui.set_gui_command(Some(target_button(opt::NEED_TARGET_POS)), false);
    ui.set_mouse_cursor(13);
    assert_eq!(ui.mouse_mode_cursor, 13);
    ui.set_scrolling(true);
    assert_eq!((ui.cursor, ui.mouse_mode_cursor), (cursor::SCROLL, 13));
    ui.set_scrolling(false);
    assert_eq!((ui.cursor, ui.mouse_mode_cursor), (cursor::ARROW, 13));
}

#[test]
fn placement_mode_anchors_turns_and_cancels() {
    let mut ui = InGameUi::default();
    let build = BuildToPlace {
        thing: 8,
        placement_view_angle: 0.5,
    };
    let fx = ui.place_build_available(Some(build), Some(ObjectId(40)));
    assert_eq!(fx, PlaceEffects::default());
    assert_eq!(ui.mouse_mode, MouseMode::BuildPlace);
    assert_eq!(ui.cursor, cursor::CROSS);
    assert_eq!(ui.pending_place_source(), ObjectId(40));
    assert_eq!(ui.placement_angle(), 0.5);
    ui.set_placement_start(Some(ICoord2D { x: 10, y: 20 }));
    ui.set_placement_end(ICoord2D { x: 30, y: 40 });
    assert!(ui.is_placement_anchored());
    assert_eq!(
        ui.placement_points(),
        (ICoord2D { x: 10, y: 20 }, ICoord2D { x: 30, y: 40 })
    );
    ui.set_placement_angle(1.25);
    assert_eq!(ui.placement_angle(), 1.25);
    // a new build while one is pending cancels the old one first, and that cancel clears the
    // construct button of the old builder
    let fx = ui.place_build_available(
        Some(BuildToPlace {
            thing: 9,
            placement_view_angle: 0.0,
        }),
        Some(ObjectId(41)),
    );
    assert_eq!(
        fx.clear_construct_button_of, None,
        "the cancel inside names no builder"
    );
    assert!(
        !ui.prevent_left_click_deselection,
        "the inner cancel already forgot the old source"
    );
    // cancel
    let fx = ui.place_build_available(None, None);
    assert_eq!(fx.clear_construct_button_of, None);
    assert_eq!(ui.mouse_mode, MouseMode::Default);
    assert_eq!(ui.cursor, cursor::ARROW);
    assert!(!ui.is_placement_anchored());
    assert_eq!(ui.placement_angle(), 0.0);
    assert!(ui.pending_place_type().is_none());
}

#[test]
fn move_hints_expire_per_source_and_skip_a_lone_immobile_unit() {
    let mut ui = InGameUi::default();
    let p = Coord3D {
        x: 1.0,
        y: 1.0,
        z: 0.0,
    };
    ui.create_move_hint(ObjectId::INVALID, p, 5, false);
    assert_eq!(ui.move_hints[0].frame, 5);
    ui.create_move_hint(ObjectId::INVALID, p, 6, true);
    assert_eq!(
        ui.move_hints[1].frame, 0,
        "a lone immobile unit makes no hint"
    );
    ui.move_hints[2].source_id = ObjectId(9);
    ui.move_hints[2].frame = 3;
    ui.create_move_hint(ObjectId(9), p, 7, false);
    assert_eq!(
        ui.move_hints[2].frame, 0,
        "the hint of the same source expired"
    );
    assert_eq!(
        ui.move_hints[1].frame, 7,
        "and a new one took the next slot"
    );
}
