//! Creating windows from a parsed `.wnd` layout, and scaling it to the display
//! (slice U1 of `docs/CLIENT_ARCHITECTURE_PLAN.md`; no packet: device code, golden test
//! in `tests/golden_window_layout.rs`).
//!
//! Counterpart: `GameClient/GUI/GameWindowManagerScript.cpp` and `WindowLayout.cpp`
//! (`vendor/GeneralsX/Core/GameEngine/Source/GameClient/GUI/`). `zh_assets::wnd` reads the
//! file into an AST; this is what the engine does with it at run time: scale each
//! `SCREENRECT` from the layout's creation resolution to the display, make it relative
//! to its parent, give the window the instance data the fields set, resolve the
//! callbacks by name and link it into the tree.
//!
//! Resolution scaling is `parseScreenRect`: each corner is multiplied by
//! `display / creation` as a `Real` (32-bit float) and truncated to an `Int`, and the
//! window's size is the difference of the truncated corners, so neighbours that touch
//! at the creation resolution still touch.
//!
//! Not done here, because it is gadget behaviour (slice U2) or the font and text
//! libraries: the sub-windows a gadget makes inside itself (scroll bars, slider thumb,
//! combo box parts, tab panes), the text the label names (`TheGameText`), the font the
//! header template picks, and the system-message calls to the parent.

use std::collections::BTreeSet;

use zh_assets::wnd::{Field, Item, Window as WndWindow, WndFile};
use zh_common::core::name_key_generator::NameKeyGenerator;

use crate::window::{
    FontSpec, GadgetData, LayoutId, WinId, WindowManager, GWS_CHECK_BOX, GWS_COMBO_BOX,
    GWS_ENTRY_FIELD, GWS_HORZ_SLIDER, GWS_PROGRESS_BAR, GWS_PUSH_BUTTON, GWS_RADIO_BUTTON,
    GWS_SCROLL_LISTBOX, GWS_STATIC_TEXT, GWS_TAB_CONTROL, GWS_TAB_PANE, GWS_USER_WINDOW,
    GWS_VERT_SLIDER, MAX_DRAW_DATA,
};
use crate::window_functions;

/// `FunctionLexicon`'s tables of window callbacks, by name. Which names a build knows
/// is the caller's: [`FunctionLexicon::engine_tables`] has the ones of the engine's base
/// tables, the renderer adds its own draw functions.
#[derive(Clone, Debug, Default)]
pub struct FunctionLexicon {
    pub draw: BTreeSet<String>,
    pub system: BTreeSet<String>,
    pub input: BTreeSet<String>,
    pub tooltip: BTreeSet<String>,
    pub layout_init: BTreeSet<String>,
    pub layout_update: BTreeSet<String>,
    pub layout_shutdown: BTreeSet<String>,
}

impl FunctionLexicon {
    /// What `FunctionLexicon::init` loads.
    pub fn engine_tables() -> Self {
        let set = |names: &[&str]| names.iter().map(|s| s.to_string()).collect();
        FunctionLexicon {
            draw: set(&window_functions::DRAW),
            system: set(&window_functions::SYSTEM),
            input: set(&window_functions::INPUT),
            tooltip: set(&window_functions::TOOLTIP),
            layout_init: set(&window_functions::LAYOUT_INIT),
            layout_update: set(&window_functions::LAYOUT_UPDATE),
            layout_shutdown: set(&window_functions::LAYOUT_SHUTDOWN),
        }
    }

    /// `gameWinDrawFunc` searches every table (`TABLE_ANY`).
    pub fn has_draw(&self, name: &str) -> bool {
        [
            &self.draw,
            &self.system,
            &self.input,
            &self.tooltip,
            &self.layout_init,
            &self.layout_update,
            &self.layout_shutdown,
        ]
        .iter()
        .any(|t| t.contains(name))
    }

    /// `winLayoutInitFunc` searches every table (`TABLE_ANY`).
    pub fn has_layout_init(&self, name: &str) -> bool {
        self.has_draw(name)
    }
}

/// What a script load gives: `WindowLayoutInfo`.
#[derive(Clone, Debug, Default)]
pub struct LayoutInfo {
    pub init: String,
    pub update: String,
    pub shutdown: String,
    pub init_resolved: bool,
    pub update_resolved: bool,
    pub shutdown_resolved: bool,
    /// The windows at file level, in file order.
    pub windows: Vec<WinId>,
}

fn gadget_style(window_type: &str) -> Option<u32> {
    Some(match window_type {
        "PUSHBUTTON" => GWS_PUSH_BUTTON,
        "RADIOBUTTON" => GWS_RADIO_BUTTON,
        "CHECKBOX" => GWS_CHECK_BOX,
        "TABCONTROL" => GWS_TAB_CONTROL,
        "VERTSLIDER" => GWS_VERT_SLIDER,
        "HORZSLIDER" => GWS_HORZ_SLIDER,
        "SCROLLLISTBOX" => GWS_SCROLL_LISTBOX,
        "COMBOBOX" => GWS_COMBO_BOX,
        "ENTRYFIELD" => GWS_ENTRY_FIELD,
        "STATICTEXT" => GWS_STATIC_TEXT,
        "PROGRESSBAR" => GWS_PROGRESS_BAR,
        "USER" => GWS_USER_WINDOW,
        "TABPANE" => GWS_TAB_PANE,
        _ => return None,
    })
}

/// `winCreateFromScript` on a parsed file: creates every window and returns the layout
/// info with the file-level windows. A window type the engine does not know makes
/// `createGadget` fail; the engine then drops that window (and, for a child, its
/// parent), which is an `Err` here.
pub fn create_from_script(
    mgr: &mut WindowManager,
    file: &WndFile,
    lexicon: &FunctionLexicon,
    names: &mut NameKeyGenerator,
) -> Result<LayoutInfo, String> {
    let mut info = LayoutInfo {
        init: file.layout.init.clone(),
        update: file.layout.update.clone(),
        shutdown: file.layout.shutdown.clone(),
        ..LayoutInfo::default()
    };
    info.init_resolved = lexicon.has_layout_init(&info.init);
    info.update_resolved = lexicon.layout_update.contains(&info.update);
    info.shutdown_resolved = lexicon.layout_shutdown.contains(&info.shutdown);
    for item in &file.items {
        if let Item::Window(w) = item {
            let id = create_window(mgr, w, None, lexicon, names)?;
            info.windows.push(id);
        }
    }
    Ok(info)
}

/// `WindowLayout::load`: the script's windows go into a new layout, each in front of
/// the one before.
pub fn create_layout(
    mgr: &mut WindowManager,
    filename: &str,
    file: &WndFile,
    lexicon: &FunctionLexicon,
    names: &mut NameKeyGenerator,
) -> Result<LayoutId, String> {
    let info = create_from_script(mgr, file, lexicon, names)?;
    let layout = mgr.new_layout(filename);
    for &w in &info.windows {
        mgr.layout_add_window(layout, w);
    }
    let l = mgr.layout_mut(layout);
    // `setInit` and the others store the function; a name that is `[None]` or not in
    // the tables leaves it null.
    l.init = info.init_resolved.then(|| info.init.clone());
    l.update = info.update_resolved.then(|| info.update.clone());
    l.shutdown = info.shutdown_resolved.then(|| info.shutdown.clone());
    Ok(layout)
}

/// `parseWindow` + `createWindow` + `parseChildWindows` for one window of the AST.
fn create_window(
    mgr: &mut WindowManager,
    w: &WndWindow,
    parent: Option<WinId>,
    lexicon: &FunctionLexicon,
    names: &mut NameKeyGenerator,
) -> Result<WinId, String> {
    let (display_w, display_h) = mgr.display_size();
    // `parseScreenRect`: scaled corners, then relative to the parent's screen position.
    let (lx, ly, width, height) = w.screen_rect.scaled(display_w, display_h);
    let (x, y) = match parent {
        Some(p) => {
            let (px, py) = mgr.win_get_screen_position(p);
            (lx - px, ly - py)
        }
        None => (lx, ly),
    };

    // The instance data the fields set, in file order (later fields win).
    let mut status = 0u32;
    let mut style = 0u32;
    let text_colors = |c| crate::window::TextDraw {
        color: c,
        border_color: c,
    };
    let mut enabled_text = text_colors(w.default_text_color);
    let mut disabled_text = enabled_text;
    let mut hilite_text = enabled_text;
    let mut name = String::new();
    let mut id = 0i32;
    let mut cb = crate::window::CallbackNames::default();
    let mut font: Option<FontSpec> = None;
    let mut header = String::new();
    let mut text_label = String::new();
    let mut tooltip_label = String::new();
    let mut tooltip_delay = -1;
    let mut image_offset = (0, 0);
    let mut gadget = GadgetData::None;
    let mut enabled_draw: [crate::window::DrawData; MAX_DRAW_DATA] = Default::default();
    let mut disabled_draw = enabled_draw.clone();
    let mut hilite_draw = enabled_draw.clone();
    let mut part_draw = std::collections::BTreeMap::new();

    for f in &w.fields {
        match f {
            Field::Name(n) => {
                name = n.clone();
                id = names.name_to_key(n).0;
            }
            Field::Status(bits) => status = *bits,
            Field::Style(bits) => style = *bits,
            Field::SystemCallback(n) => {
                cb.system = Some(n.clone());
                cb.system_resolved = lexicon.system.contains(n);
            }
            Field::InputCallback(n) => {
                cb.input = Some(n.clone());
                cb.input_resolved = lexicon.input.contains(n);
            }
            Field::TooltipCallback(n) => {
                cb.tooltip = Some(n.clone());
                cb.tooltip_resolved = lexicon.tooltip.contains(n);
            }
            Field::DrawCallback(n) => {
                cb.draw = Some(n.clone());
                cb.draw_resolved = lexicon.has_draw(n);
            }
            Field::Font { name, size, bold } => {
                font = Some(FontSpec {
                    name: name.clone(),
                    size: *size,
                    bold: *bold,
                })
            }
            Field::HeaderTemplate(n) => header = n.clone(),
            Field::ListboxData(d) => gadget = GadgetData::ListBox(d.clone()),
            Field::ComboBoxData(d) => gadget = GadgetData::ComboBox(d.clone()),
            Field::SliderData { min_val, max_val } => {
                gadget = GadgetData::Slider {
                    min_val: *min_val,
                    max_val: *max_val,
                }
            }
            Field::RadioButtonData { group } => gadget = GadgetData::RadioButton { group: *group },
            Field::TooltipText(t) => tooltip_label = t.clone().unwrap_or_default(),
            Field::TooltipDelay(d) => tooltip_delay = *d,
            Field::Text(t) => text_label = t.clone(),
            Field::TextColor(c) => {
                enabled_text = crate::window::TextDraw {
                    color: c.enabled,
                    border_color: c.enabled_border,
                };
                disabled_text = crate::window::TextDraw {
                    color: c.disabled,
                    border_color: c.disabled_border,
                };
                hilite_text = crate::window::TextDraw {
                    color: c.hilite,
                    border_color: c.hilite_border,
                };
            }
            Field::StaticTextData { centered } => {
                gadget = GadgetData::StaticText {
                    centered: *centered,
                }
            }
            Field::TextEntryData(d) => gadget = GadgetData::TextEntry(d.clone()),
            Field::TabControlData(d) => gadget = GadgetData::TabControl(d.clone()),
            Field::DrawData { token, entries } => {
                let target = match token.as_str() {
                    "ENABLEDDRAWDATA" => Some(&mut enabled_draw),
                    "DISABLEDDRAWDATA" => Some(&mut disabled_draw),
                    "HILITEDRAWDATA" => Some(&mut hilite_draw),
                    _ => None,
                };
                match target {
                    Some(t) => {
                        for (slot, e) in t.iter_mut().zip(entries) {
                            *slot = e.into();
                        }
                    }
                    None => {
                        part_draw.insert(token.clone(), entries.iter().map(Into::into).collect());
                    }
                }
            }
            Field::ImageOffset { x, y } => image_offset = (*x, *y),
            Field::Data(d) => {
                // The older script version's `DATA` field, by window type.
                use zh_assets::wnd::LegacyData as L;
                match d {
                    L::Slider { min_val, max_val } => {
                        gadget = GadgetData::Slider {
                            min_val: *min_val,
                            max_val: *max_val,
                        }
                    }
                    L::StaticText { centered } => {
                        gadget = GadgetData::StaticText {
                            centered: *centered,
                        }
                    }
                    L::RadioButton { group } => gadget = GadgetData::RadioButton { group: *group },
                    L::Entry { .. } | L::Listbox { .. } | L::None => {}
                }
            }
            Field::Tooltip | Field::Unknown { .. } => {}
        }
    }

    // `createGadget` / `createWindow`: the type adds its style bit.
    let Some(type_style) = gadget_style(&w.window_type) else {
        return Err(format!("unknown window type {}", w.window_type));
    };
    style |= type_style;

    let win = mgr.win_create(parent, status, x, y, width, height);
    {
        let gw = mgr.window_mut(win);
        gw.style = style;
        gw.id = id;
        gw.name = name;
        gw.text_label = text_label;
        gw.tooltip_label = tooltip_label;
        gw.tooltip_delay = tooltip_delay;
        gw.header_template = header;
        gw.font = font;
        gw.image_offset = image_offset;
        gw.enabled_draw = enabled_draw;
        gw.disabled_draw = disabled_draw;
        gw.hilite_draw = hilite_draw;
        gw.part_draw = part_draw;
        gw.enabled_text = enabled_text;
        gw.disabled_text = disabled_text;
        gw.hilite_text = hilite_text;
        gw.callbacks = cb;
        gw.gadget = gadget;
    }
    // `gogoGadget*`: the gadget's callbacks, owner, data and inner windows; a radio button
    // keeps the name key of the layout file ahead of the `:` of its name.
    let screen = {
        let n = &mgr.window(win).name;
        let file = n.split(':').next().unwrap_or("");
        names.name_to_key(file).0
    };
    mgr.init_gadget(win, screen);
    assign_part_draw_data(mgr, win);
    // The callbacks the layout names (and the lexicon knows) replace the gadget's own.
    {
        let gw = mgr.window_mut(win);
        if gw.callbacks.system_resolved {
            if let Some(n) = gw.callbacks.system.clone() {
                gw.system = crate::gadget::Callback::from_name(&n);
            }
        }
        if gw.callbacks.input_resolved {
            if let Some(n) = gw.callbacks.input.clone() {
                gw.input = crate::gadget::Callback::from_name(&n);
            }
        }
    }
    // `setWindowText`: a text entry takes its label itself as its text (the other gadgets
    // take the game text the label names, which is the caller's to set).
    if mgr.window(win).style & GWS_ENTRY_FIELD != 0 && !mgr.window(win).text_label.is_empty() {
        let label = mgr.window(win).text_label.clone();
        mgr.text_entry_set_text(&mut crate::gadget::NoHost, win, &label);
    }
    for child in w.windows() {
        create_window(mgr, child, Some(win), lexicon, names)?;
    }
    if mgr.window(win).style & GWS_TAB_CONTROL != 0 {
        mgr.tab_control_fixup_sub_pane_list(win);
    }
    Ok(win)
}

/// The draw data the script gives to the windows a list box or a combo box builds inside
/// itself (`createGadget`, after `gogoGadgetListBox` / `gogoGadgetComboBox`).
fn assign_part_draw_data(mgr: &mut WindowManager, win: WinId) {
    use crate::window::{DrawData, MAX_DRAW_DATA};
    let style = mgr.window(win).style;
    let part = |mgr: &mut WindowManager, target: Option<WinId>, tokens: [&str; 3]| {
        let Some(t) = target else { return };
        let get = |mgr: &WindowManager, tok: &str| -> [DrawData; MAX_DRAW_DATA] {
            let mut out: [DrawData; MAX_DRAW_DATA] = Default::default();
            if let Some(v) = mgr.window(win).part_draw.get(tok) {
                for (slot, e) in out.iter_mut().zip(v) {
                    *slot = e.clone();
                }
            }
            out
        };
        let (e, d, h) = (
            get(mgr, tokens[0]),
            get(mgr, tokens[1]),
            get(mgr, tokens[2]),
        );
        let w = mgr.window_mut(t);
        w.enabled_draw = e;
        w.disabled_draw = d;
        w.hilite_draw = h;
    };
    let list_parts = |mgr: &mut WindowManager, list: WinId| {
        let Some(l) = mgr.list_data(list).cloned() else {
            return;
        };
        part(
            mgr,
            l.up_button,
            [
                "LISTBOXENABLEDUPBUTTONDRAWDATA",
                "LISTBOXDISABLEDUPBUTTONDRAWDATA",
                "LISTBOXHILITEUPBUTTONDRAWDATA",
            ],
        );
        part(
            mgr,
            l.down_button,
            [
                "LISTBOXENABLEDDOWNBUTTONDRAWDATA",
                "LISTBOXDISABLEDDOWNBUTTONDRAWDATA",
                "LISTBOXHILITEDOWNBUTTONDRAWDATA",
            ],
        );
        part(
            mgr,
            l.slider,
            [
                "LISTBOXENABLEDSLIDERDRAWDATA",
                "LISTBOXDISABLEDSLIDERDRAWDATA",
                "LISTBOXHILITESLIDERDRAWDATA",
            ],
        );
        let thumb = l.slider.and_then(|s| mgr.window(s).children.first().copied());
        part(
            mgr,
            thumb,
            [
                "SLIDERTHUMBENABLEDDRAWDATA",
                "SLIDERTHUMBDISABLEDDRAWDATA",
                "SLIDERTHUMBHILITEDRAWDATA",
            ],
        );
    };
    if style & GWS_SCROLL_LISTBOX != 0 {
        list_parts(mgr, win);
    } else if style & GWS_COMBO_BOX != 0 {
        let Some(c) = mgr.combo_data(win).cloned() else {
            return;
        };
        part(
            mgr,
            c.drop_down_button,
            [
                "COMBOBOXDROPDOWNBUTTONENABLEDDRAWDATA",
                "COMBOBOXDROPDOWNBUTTONDISABLEDDRAWDATA",
                "COMBOBOXDROPDOWNBUTTONHILITEDRAWDATA",
            ],
        );
        part(
            mgr,
            c.edit_box,
            [
                "COMBOBOXEDITBOXENABLEDDRAWDATA",
                "COMBOBOXEDITBOXDISABLEDDRAWDATA",
                "COMBOBOXEDITBOXHILITEDRAWDATA",
            ],
        );
        part(
            mgr,
            c.list_box,
            [
                "COMBOBOXLISTBOXENABLEDDRAWDATA",
                "COMBOBOXLISTBOXDISABLEDDRAWDATA",
                "COMBOBOXLISTBOXHILITEDRAWDATA",
            ],
        );
        if let Some(l) = c.list_box {
            list_parts(mgr, l);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lexicon() -> FunctionLexicon {
        FunctionLexicon::engine_tables()
    }

    fn file(text: &str) -> WndFile {
        zh_assets::wnd::parse(text.as_bytes()).expect("parses")
    }

    const SAMPLE: &str = "FILE_VERSION = 2;\nSTARTLAYOUTBLOCK\n  LAYOUTINIT = [None];\n  LAYOUTUPDATE = [None];\n  LAYOUTSHUTDOWN = [None];\nENDLAYOUTBLOCK\nWINDOW\n  WINDOWTYPE = USER;\n  SCREENRECT = UPPERLEFT: 100 100,\n              BOTTOMRIGHT: 500 400,\n              CREATIONRESOLUTION: 800 600;\n  NAME = \"Sample.wnd:Root\";\n  STATUS = ENABLED+IMAGE;\n  STYLE = USER;\n  SYSTEMCALLBACK = \"PassMessagesToParentSystem\";\n  INPUTCALLBACK = \"NoSuchInput\";\n  FONT = NAME: \"Arial\", SIZE: 12, BOLD: 1;\n  ENABLEDDRAWDATA = IMAGE: NoImage, COLOR: 1 2 3 4, BORDERCOLOR: 5 6 7 8,\n    IMAGE: NoImage, COLOR: 0 0 0 0, BORDERCOLOR: 0 0 0 0,\n    IMAGE: NoImage, COLOR: 0 0 0 0, BORDERCOLOR: 0 0 0 0,\n    IMAGE: NoImage, COLOR: 0 0 0 0, BORDERCOLOR: 0 0 0 0,\n    IMAGE: NoImage, COLOR: 0 0 0 0, BORDERCOLOR: 0 0 0 0,\n    IMAGE: NoImage, COLOR: 0 0 0 0, BORDERCOLOR: 0 0 0 0,\n    IMAGE: NoImage, COLOR: 0 0 0 0, BORDERCOLOR: 0 0 0 0,\n    IMAGE: NoImage, COLOR: 0 0 0 0, BORDERCOLOR: 0 0 0 0,\n    IMAGE: NoImage, COLOR: 0 0 0 0, BORDERCOLOR: 0 0 0 0;\n  CHILD\n  WINDOW\n    WINDOWTYPE = PUSHBUTTON;\n    SCREENRECT = UPPERLEFT: 150 150,\n                BOTTOMRIGHT: 250 200,\n                CREATIONRESOLUTION: 800 600;\n    NAME = \"Sample.wnd:Button\";\n    STATUS = ENABLED;\n    STYLE = PUSHBUTTON+MOUSETRACK;\n    TEXT = \"GUI:OK\";\n  END\n  ENDALLCHILDREN\nEND\n";

    #[test]
    fn sample_layout_scales_and_nests() {
        let f = file(SAMPLE);
        let mut mgr = WindowManager::new(1024, 768);
        let mut names = NameKeyGenerator::new();
        names.init();
        let info = create_from_script(&mut mgr, &f, &lexicon(), &mut names).unwrap();
        let root = info.windows[0];
        let r = mgr.window(root);
        // x 100*1.28, y 100*1.28, w (500-100)*1.28, h (400-100)*1.28 on 1024x768.
        assert_eq!(r.region.0, (128, 128));
        assert_eq!(r.size, (512, 384));
        assert_eq!(
            r.callbacks.system.as_deref(),
            Some("PassMessagesToParentSystem")
        );
        assert!(r.callbacks.system_resolved);
        assert!(!r.callbacks.input_resolved);
        assert_eq!(
            r.enabled_draw[0].color,
            zh_assets::wnd::make_color(1, 2, 3, 4)
        );
        assert_eq!(r.font.as_ref().map(|f| f.size), Some(12));
        let button = mgr.window(root).children[0];
        let b = mgr.window(button);
        // 150*1.28 = 192, minus the parent's 128.
        assert_eq!(b.region.0, (64, 64));
        assert_eq!(b.size, (128, 64));
        assert_eq!(b.style, GWS_PUSH_BUTTON | (1 << 10));
        assert_eq!(b.text_label, "GUI:OK");
        assert_eq!(mgr.win_get_screen_position(button), (192, 192));
        assert_eq!(mgr.win_get_window_from_id(None, b.id), Some(button));
    }

    #[test]
    fn creation_resolution_equal_to_the_display_changes_nothing() {
        let f = file(SAMPLE);
        let mut mgr = WindowManager::new(800, 600);
        let mut names = NameKeyGenerator::new();
        names.init();
        let info = create_from_script(&mut mgr, &f, &lexicon(), &mut names).unwrap();
        let r = mgr.window(info.windows[0]);
        assert_eq!((r.region.0, r.size), ((100, 100), (400, 300)));
    }

    #[test]
    fn a_layout_lists_its_windows_and_hit_tests_find_the_button() {
        let f = file(SAMPLE);
        let mut mgr = WindowManager::new(800, 600);
        let mut names = NameKeyGenerator::new();
        names.init();
        let layout = create_layout(&mut mgr, "Sample.wnd", &f, &lexicon(), &mut names).unwrap();
        assert_eq!(mgr.layout(layout).windows.len(), 1);
        assert_eq!(mgr.layout(layout).init, None);
        let hit = mgr.get_window_under_cursor(160, 160, false).unwrap();
        assert_eq!(mgr.window(hit).name, "Sample.wnd:Button");
        let hit = mgr.get_window_under_cursor(110, 110, false).unwrap();
        assert_eq!(mgr.window(hit).name, "Sample.wnd:Root");
    }
}
