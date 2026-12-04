//! Text in the window system: the string table (`GameText`), the fonts of windows and the drawing
//! of the text of gadgets (`docs/CLIENT_ARCHITECTURE_PLAN.md`, text slice).
//!
//! * [`GameText`] is `TheGameText->fetch`: `Generals.csf` (or `Generals.str`) by label, and
//!   `MISSING: 'label'` for a label it does not know
//!   (`vendor/GeneralsX/Core/GameEngine/Source/GameClient/GameText.cpp`).
//! * [`TextUi`] owns the font library and answers the window system's measuring hooks
//!   (`DisplayString::getWidth`, `winFontHeight`, `getSize`).
//! * [`resolve_labels`] is `setWindowText` of `GameWindowManagerScript.cpp`: the text a label names
//!   goes into each gadget, and a header template gives the font.
//! * [`draw_window_text`] is the text half of `W3DGadgetPushButtonImageDraw`,
//!   `W3DGadgetStaticTextDraw`, `W3DGadgetCheckBoxImageDraw` and the radio button's: colours from
//!   the window's text colours with the border colour as the shadow, positions and word wrap as the
//!   reference computes them, and the clip region of static text.

use std::collections::BTreeMap;

use zh_assets::client_ini::game::GlobalLanguage;
use zh_assets::client_ini::ui::HeaderTemplate;
use zh_client_core::gadget::GuiHost;
use zh_client_core::window::{
    FontSpec, GadgetData, GameWindow, WinId, WindowManager, GWS_CHECK_BOX, GWS_COMBO_BOX,
    GWS_ENTRY_FIELD,
    GWS_PUSH_BUTTON, GWS_RADIO_BUTTON, GWS_SCROLL_LISTBOX, GWS_STATIC_TEXT, WIN_STATE_HILITED, WIN_STATUS_ENABLED, WIN_STATUS_HIDDEN,
};
use zh_render::{FontId, FontLibrary, OverlayQuad, TextFormat, TextStyle};

/// `WIN_STATUS_WRAP_CENTERED`.
pub const WIN_STATUS_WRAP_CENTERED: u32 = 0x0004_0000;
/// `WIN_STATUS_HOTKEY_TEXT`.
pub const WIN_STATUS_HOTKEY_TEXT: u32 = 0x0010_0000;
/// `WIN_STATUS_SHORTCUT_BUTTON`.
pub const WIN_STATUS_SHORTCUT_BUTTON: u32 = 0x0400_0000;
/// `WIN_COLOR_UNDEFINED`.
const COLOR_UNDEFINED: i32 = 0x00ff_ffff;
/// `WIN_STATUS_ONE_LINE`: a list or entry that does not wrap or scroll sideways in lines.
const WIN_STATUS_ONE_LINE: u32 = 0x0000_4000;

/// The reference's display is 800 by 600 when it works out font scales.
const DEFAULT_DISPLAY: (f32, f32) = (800.0, 600.0);

/// Where the string table is, in the archives.
const CSF_PATHS: [&str; 2] = ["Data\\English\\Generals.csf", "Data\\English\\generals.csf"];
const STR_PATHS: [&str; 2] = ["Data\\English\\Generals.str", "Data\\English\\generals.str"];

/// `TheGameText`.
#[derive(Debug, Clone, Default)]
pub struct GameText {
    strings: BTreeMap<String, String>,
}

fn utf16(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

impl GameText {
    /// A table with nothing in it: every label is missing.
    pub fn empty() -> Self {
        Self::default()
    }

    /// The strings of a compiled table.
    pub fn from_csf(bytes: &[u8]) -> Option<Self> {
        let csf = zh_assets::csf::parse(bytes).ok()?;
        let strings = csf
            .entries
            .iter()
            .map(|e| (e.label.to_ascii_lowercase(), utf16(&e.text)))
            .collect();
        Some(Self { strings })
    }

    /// The strings of a `.str` file.
    pub fn from_str_file(bytes: &[u8]) -> Self {
        let file = zh_assets::str_file::parse(bytes);
        let strings = file
            .entries
            .iter()
            .map(|e| (e.label.to_ascii_lowercase(), utf16(&e.text)))
            .collect();
        Self { strings }
    }

    /// The table the game has: `Generals.str` when it is there, as the reference prefers it, else
    /// `Generals.csf`.
    pub fn load(read: &dyn Fn(&str) -> Option<Vec<u8>>) -> Self {
        for p in STR_PATHS {
            if let Some(b) = read(p) {
                return Self::from_str_file(&b);
            }
        }
        for p in CSF_PATHS {
            if let Some(t) = read(p).and_then(|b| Self::from_csf(&b)) {
                return t;
            }
        }
        Self::empty()
    }

    pub fn len(&self) -> usize {
        self.strings.len()
    }

    pub fn is_empty(&self) -> bool {
        self.strings.is_empty()
    }

    /// The string of a label, if the table has it.
    pub fn get(&self, label: &str) -> Option<&str> {
        self.strings
            .get(&label.to_ascii_lowercase())
            .map(String::as_str)
    }

    /// `GameTextManager::fetch`: the string, or `MISSING: 'label'`.
    pub fn fetch(&self, label: &str) -> String {
        match self.get(label) {
            Some(s) => s.to_string(),
            None => format!("MISSING: '{label}'"),
        }
    }

    /// A string with its `%d` (or `%u`, `%ls`, `%s`) filled by `value`, one conversion only.
    pub fn format_one(&self, label: &str, fallback: &str, value: &str) -> String {
        let fmt = self.get(label).unwrap_or(fallback);
        for conv in ["%ls", "%d", "%u", "%s"] {
            if let Some(at) = fmt.find(conv) {
                return format!("{}{}{}", &fmt[..at], value, &fmt[at + conv.len()..]);
            }
        }
        fmt.to_string()
    }
}

/// `ARGB` (`Color`) to red, green, blue, alpha in 0 to 1.
pub fn argb(c: i32) -> [f32; 4] {
    let c = c as u32;
    let ch = |shift: u32| ((c >> shift) & 0xff) as f32 / 255.0;
    [ch(16), ch(8), ch(0), ch(24)]
}

/// The fonts and strings of the window system, and the display they are scaled for.
pub struct TextUi {
    pub lib: FontLibrary,
    pub text: GameText,
    pub language: GlobalLanguage,
    pub header_templates: BTreeMap<String, HeaderTemplate>,
    display: (i32, i32),
    /// The font `winFontHeight` was last asked about: the font a list's rows measure in.
    last_font: Option<FontSpec>,
    /// `drawTextEntryText`'s `drawCnt`: the caret shows on alternate runs of eight draws.
    caret_count: u8,
}

impl TextUi {
    pub fn new(text: GameText, language: GlobalLanguage, display: (i32, i32)) -> Self {
        Self {
            lib: FontLibrary::new(),
            text,
            language,
            header_templates: BTreeMap::new(),
            display,
            last_font: None,
            caret_count: 0,
        }
    }

    /// A text engine with no strings and the default language (tests).
    pub fn bare() -> Self {
        Self::new(GameText::empty(), GlobalLanguage::default(), (800, 600))
    }

    pub fn set_display(&mut self, display: (i32, i32)) {
        self.display = display;
    }

    /// `GlobalLanguage::adjustFontSize` with `getResolutionFontSizeScale`.
    pub fn adjust_font_size(&self, size: i32) -> i32 {
        let scaler = if self.language.resolution_font_size_adjustment > 0.0 {
            self.language.resolution_font_size_adjustment
        } else {
            0.7
        };
        let (w, h) = (self.display.0 as f32, self.display.1 as f32);
        let (dw, dh) = DEFAULT_DISPLAY;
        let mut f = match self.language.resolution_font_size_method {
            1 => 1.0 + (w / dw - 1.0) * scaler,
            2 => 1.0 + ((w / dw).min(h / dh) - 1.0) * scaler,
            3 => {
                let (mut w2, mut h2) = (w, h);
                let aspect = w / h;
                if aspect > 1.8 {
                    w2 = 1.8 * h;
                } else if aspect < 1.0 {
                    h2 = w;
                }
                1.0 + ((w2 / dw + h2 / dh) * 0.5 - 1.0) * scaler
            }
            _ => (1.0 + (w / dw - 1.0) * scaler).min(2.0),
        };
        if f < 1.0 {
            f = 1.0;
        }
        (size as f32 * f).floor() as i32
    }

    /// The font a gadget gets when its layout names none: `DefaultWindowFont` of the language
    /// data, else Arial.
    pub fn default_font(&self) -> FontSpec {
        let d = &self.language.default_window_font;
        if d.name.is_empty() || d.size <= 0 {
            FontSpec {
                name: "Arial".to_string(),
                size: 12,
                bold: 0,
            }
        } else {
            FontSpec {
                name: d.name.clone(),
                size: d.size,
                bold: d.bold as i32,
            }
        }
    }

    /// The font of a spec, from the library.
    pub fn font(&mut self, spec: &FontSpec) -> Option<FontId> {
        self.lib.get(&spec.name, spec.size.max(1), spec.bold != 0)
    }

    /// The font of a window: its own, or the default.
    pub fn window_font(&mut self, w: &GameWindow) -> Option<FontId> {
        let spec = w.font.clone().unwrap_or_else(|| self.default_font());
        self.font(&spec)
    }

    /// `DisplayString::getSize` of `text` in a font.
    pub fn size_of(&mut self, spec: &FontSpec, text: &str, word_wrap: i32) -> (i32, i32) {
        match self.font(spec) {
            Some(f) => self.lib.measure(
                f,
                text,
                TextFormat {
                    word_wrap,
                    hard_wrap: self.language.use_hard_wrap != 0,
                    ..Default::default()
                },
            ),
            None => (0, 0),
        }
    }

    /// Draws a string (`DisplayString::draw`) in a font. The quads go on `out`.
    pub fn draw(
        &mut self,
        spec: &FontSpec,
        text: &str,
        fmt: TextFormat,
        style: &TextStyle,
        out: &mut Vec<OverlayQuad>,
    ) {
        if let Some(f) = self.font(spec) {
            let fmt = TextFormat {
                hard_wrap: self.language.use_hard_wrap != 0,
                ..fmt
            };
            self.lib.draw(f, text, fmt, style, out);
        }
    }
}

/// The measuring hooks the gadgets use (`DisplayString::getWidth`, `winFontHeight`,
/// `getSize`), over the text engine.
impl GuiHost for TextUi {
    fn text_width(&mut self, win: &GameWindow, text: &str) -> i32 {
        match self.window_font(win) {
            Some(f) => self.lib.text_width(f, text, None),
            None => 0,
        }
    }

    fn font_height(&mut self, font: &FontSpec) -> i32 {
        self.last_font = Some(font.clone());
        match self.font(font) {
            Some(f) => self.lib.char_height(f),
            None => font.size,
        }
    }

    fn default_font(&mut self) -> FontSpec {
        TextUi::default_font(self)
    }

    fn text_height(&mut self, text: &str, word_wrap: i32) -> i32 {
        let spec = self
            .last_font
            .clone()
            .unwrap_or_else(|| self.default_font());
        self.size_of(&spec, text, word_wrap).1
    }
}

/// `setWindowText` for the windows of a tree: the string a label names goes into each gadget
/// (a text entry keeps its label as its text, which the layout loader did), and the font a
/// header template names, scaled for the display, goes to the window.
pub fn resolve_labels(mgr: &mut WindowManager, ui: &mut TextUi) {
    let roots = mgr.top_level().to_vec();
    resolve_labels_from(mgr, ui, roots);
}

/// [`resolve_labels`] for the windows under `roots` only (one screen of the shell).
pub fn resolve_labels_from(mgr: &mut WindowManager, ui: &mut TextUi, roots: Vec<WinId>) {
    let mut stack: Vec<WinId> = roots;
    while let Some(id) = stack.pop() {
        let (label, header, style, children) = {
            let w = mgr.window(id);
            (
                w.text_label.clone(),
                w.header_template.clone(),
                w.style,
                w.children.clone(),
            )
        };
        stack.extend(children);
        if !header.is_empty() {
            let t = ui
                .header_templates
                .get(&header)
                .or_else(|| ui.header_templates.get(&header.to_ascii_lowercase()))
                .cloned();
            if let Some(t) = t {
                mgr.window_mut(id).font = Some(FontSpec {
                    name: t.font_name,
                    size: ui.adjust_font_size(t.point),
                    bold: t.bold as i32,
                });
            }
        }
        if label.is_empty() || style & zh_client_core::window::GWS_ENTRY_FIELD != 0 {
            continue;
        }
        let text = ui.text.fetch(&label);
        if style & (GWS_PUSH_BUTTON | GWS_RADIO_BUTTON | GWS_CHECK_BOX | GWS_STATIC_TEXT) != 0 {
            mgr.gadget_set_text(&mut zh_client_core::gadget::NoHost, id, &text);
        } else {
            mgr.win_set_text(id, &text);
        }
    }
}

/// The text a window shows: static text keeps its own, the other gadgets the window's.
fn window_text(mgr: &WindowManager, id: WinId) -> String {
    let w = mgr.window(id);
    if w.style & GWS_STATIC_TEXT != 0 {
        mgr.static_text_get_text(id)
    } else if w.style & (GWS_PUSH_BUTTON | GWS_RADIO_BUTTON | GWS_CHECK_BOX | GWS_COMBO_BOX) != 0 {
        w.text.clone()
    } else {
        String::new()
    }
}

/// The text colour and shadow colour of a window in its state, `None` when undefined.
fn text_colors(w: &GameWindow, hilite: bool) -> (Option<[f32; 4]>, Option<[f32; 4]>) {
    let set = if !w.has_status(WIN_STATUS_ENABLED) {
        &w.disabled_text
    } else if hilite && w.state & WIN_STATE_HILITED != 0 {
        &w.hilite_text
    } else {
        &w.enabled_text
    };
    let c = |c: i32| (c != COLOR_UNDEFINED).then(|| argb(c));
    (c(set.color), c(set.border_color))
}

/// The text of one window, drawn as its gadget's draw function does. Nothing for a hidden
/// window, one without text, or a kind that draws none.
pub fn draw_window_text(
    mgr: &WindowManager,
    id: WinId,
    ui: &mut TextUi,
    out: &mut Vec<OverlayQuad>,
) {
    draw_window_text_or(mgr, id, ui, None, out);
}

/// [`draw_window_text`] with a colour for a window whose text colour is undefined.
pub fn draw_window_text_or(
    mgr: &WindowManager,
    id: WinId,
    ui: &mut TextUi,
    fallback: Option<[f32; 4]>,
    out: &mut Vec<OverlayQuad>,
) {
    let w = mgr.window(id);
    if w.has_status(WIN_STATUS_HIDDEN) {
        return;
    }
    if w.style & GWS_SCROLL_LISTBOX != 0 {
        draw_list_rows(mgr, id, ui, out);
        return;
    }
    if w.style & GWS_ENTRY_FIELD != 0 {
        draw_entry_text(mgr, id, ui, out);
        return;
    }
    let text = window_text(mgr, id);
    if text.is_empty() {
        return;
    }
    let (ox, oy) = mgr.win_get_screen_position(id);
    let (sw, sh) = w.size;
    let spec = w.font.clone().unwrap_or_else(|| ui.default_font());
    let is_static = w.style & GWS_STATIC_TEXT != 0;
    let (color, drop) = text_colors(w, !is_static);
    let Some(color) = color.or(fallback) else {
        return;
    };
    let drop = drop.or(fallback.map(|_| [0.0, 0.0, 0.0, 1.0]));
    let centered_wrap = w.status & WIN_STATUS_WRAP_CENTERED != 0;
    let mut fmt = TextFormat {
        centered: centered_wrap,
        ..Default::default()
    };
    let mut style = TextStyle::new(ox, oy, color, drop);
    let (x, y);
    if w.style & GWS_PUSH_BUTTON != 0 {
        fmt.word_wrap = sw;
        let (tw, th) = ui.size_of(&spec, &text, fmt.word_wrap);
        if w.status & WIN_STATUS_SHORTCUT_BUTTON != 0 {
            (x, y) = (ox + 2, oy);
        } else {
            (x, y) = (ox + sw / 2 - tw / 2, oy + sh / 2 - th / 2);
        }
    } else if is_static {
        fmt.word_wrap = sw - 10;
        fmt.hotkey = w.status & WIN_STATUS_HOTKEY_TEXT != 0;
        let (tw, th) = ui.size_of(&spec, &text, fmt.word_wrap);
        let centered = matches!(w.gadget, GadgetData::StaticText { centered: true });
        // `TextData` margins: 7, and centred vertically (`GameWindowManagerScript.cpp`).
        x = if centered {
            ox + sw / 2 - tw / 2
        } else {
            ox + 7
        };
        y = oy + sh / 2 - th / 2;
        style.clip = Some([ox, oy, ox + sw, oy + sh]);
    } else if w.style & GWS_CHECK_BOX != 0 {
        let (_, th) = ui.size_of(&spec, &text, 0);
        (x, y) = (ox + sh, oy + sh / 2 - th / 2);
    } else if w.style & GWS_COMBO_BOX != 0 {
        // `W3DGadgetComboBoxDraw`: the title one pixel in from the top left corner.
        (x, y) = (ox + 1, oy);
    } else {
        let (tw, th) = ui.size_of(&spec, &text, 0);
        (x, y) = (ox + sw / 2 - tw / 2, oy + sh / 2 - th / 2);
    }
    style.x = x;
    style.y = y;
    ui.draw(&spec, &text, fmt, &style, out);
}

/// `drawListBoxText`: the text cells of the rows in view. A row is `height + 1` tall, the list is
/// scrolled by `displayPos`, a cell's text starts `TEXT_X_OFFSET` (5) into its column and is
/// clipped to the column and to the list, in the cell's own colour with a black drop shadow. The
/// selection highlight is not text and is not drawn here.
fn draw_list_rows(mgr: &WindowManager, id: WinId, ui: &mut TextUi, out: &mut Vec<OverlayQuad>) {
    use zh_client_core::gadget_list::LISTBOX_TEXT;
    let w = mgr.window(id);
    let Some(list) = mgr.list_data(id) else {
        return;
    };
    let (x, y) = mgr.win_get_screen_position(id);
    let (mut width, height) = w.size;
    let slider_shown = list
        .slider
        .is_some_and(|s| !mgr.window(s).has_status(WIN_STATUS_HIDDEN));
    if let (true, Some(s)) = (slider_shown, list.slider) {
        width -= mgr.window(s).size.0;
    }
    let spec = w.font.clone().unwrap_or_else(|| ui.default_font());
    let one_line = w.status & WIN_STATUS_ONE_LINE != 0;
    let (clip_lo_y, clip_hi_y) = (y - 3, y + height - 1);
    let drop = Some([0.0, 0.0, 0.0, 1.0]);
    let mut draw_y = y - list.display_pos;
    for (i, row) in list.rows.iter().enumerate() {
        if i > 0 && list.rows[i - 1].list_height > list.display_pos + list.display_height {
            break;
        }
        if i as i32 == list.end_pos {
            break;
        }
        if row.list_height < list.display_pos {
            draw_y += row.height + 1;
            continue;
        }
        let line = row.height + 1;
        let mut column_x = x;
        for (j, cell) in row.cells.iter().flatten().enumerate() {
            let column_width = list.column_width.get(j).copied().unwrap_or(width);
            let right = if list.columns == 1 && !slider_shown {
                column_x + width - 3
            } else {
                column_x + column_width
            };
            if cell.cell_type == LISTBOX_TEXT && !cell.text.is_empty() {
                let fmt = TextFormat {
                    word_wrap: if one_line { 0 } else { cell.wrap },
                    ..Default::default()
                };
                let mut style = TextStyle::new(column_x + 5, draw_y, argb(cell.color as i32), drop);
                style.clip = Some([
                    column_x,
                    draw_y.max(clip_lo_y),
                    right,
                    (draw_y + row.height).min(clip_hi_y),
                ]);
                ui.draw(&spec, &cell.text, fmt, &style, out);
            }
            column_x += column_width;
        }
        draw_y += line;
        let _ = line;
    }
}

/// `W3DGadgetTextEntryDraw` and `drawTextEntryText`: the text 5 pixels into the field (centred
/// vertically for a one line field), a secret field as asterisks, scrolled left by half the field
/// when the text is wider than it, and a two pixel caret after the text while the field or its
/// parent has the focus, blinking.
fn draw_entry_text(mgr: &WindowManager, id: WinId, ui: &mut TextUi, out: &mut Vec<OverlayQuad>) {
    let w = mgr.window(id);
    let secret = matches!(&w.gadget, GadgetData::TextEntry(e) if e.secret_text);
    let typed = mgr.text_entry_get_text(id);
    let text = if secret {
        "*".repeat(typed.chars().count())
    } else {
        typed
    };
    let (ox, oy) = mgr.win_get_screen_position(id);
    let (sw, sh) = w.size;
    let spec = w.font.clone().unwrap_or_else(|| ui.default_font());
    let (color, drop) = text_colors(w, true);
    let Some(color) = color else {
        return;
    };
    let start_offset = 5;
    let width = sw - 2 * start_offset;
    let font_height = GuiHost::font_height(ui, &spec);
    let x = ox + start_offset;
    let y = if w.status & WIN_STATUS_ONE_LINE != 0 {
        oy + sh / 2 - font_height / 2
    } else {
        oy + start_offset
    };
    let text_width = if text.is_empty() {
        0
    } else {
        ui.size_of(&spec, &text, 0).0
    };
    let (draw_x, cursor) = if text_width < width {
        (x, x + text_width)
    } else {
        // Scrolled by whole half widths so the end stays in view.
        let div = text_width / (width / 2).max(1) - 1;
        (x - div * (width / 2), text_width - div * (width / 2) + x)
    };
    if !text.is_empty() {
        let mut style = TextStyle::new(draw_x, y, color, drop);
        style.clip = Some([x, oy, x + width, oy + sh]);
        ui.draw(&spec, &text, TextFormat::default(), &style, out);
    }
    let focused = mgr.win_get_focus() == Some(id)
        || w.parent.is_some_and(|p| mgr.win_get_focus() == Some(p));
    if focused {
        ui.caret_count = ui.caret_count.wrapping_add(1);
        if (ui.caret_count >> 3) & 1 == 1 {
            out.push(OverlayQuad::fill(
                cursor as f32,
                (oy + 3) as f32,
                2.0,
                (sh - 6) as f32,
                color,
            ));
        }
    }
}

/// The text of a whole tree of windows, back to front (a screen whose windows are all gadgets
/// of the kinds above: a menu).
pub fn draw_tree_text(mgr: &WindowManager, ui: &mut TextUi, out: &mut Vec<OverlayQuad>) {
    fn go(mgr: &WindowManager, id: WinId, ui: &mut TextUi, out: &mut Vec<OverlayQuad>) {
        if mgr.window(id).has_status(WIN_STATUS_HIDDEN) {
            return;
        }
        draw_window_text(mgr, id, ui, out);
        for &c in mgr.window(id).children.iter().rev() {
            go(mgr, c, ui, out);
        }
    }
    for &id in mgr.top_level().iter().rev() {
        go(mgr, id, ui, out);
    }
}

/// The font of a language data entry (`FontDesc`), or a default when it names none.
fn desc_font(
    d: &zh_assets::client_ini::game::FontDesc,
    ui: &TextUi,
    fallback_size: i32,
) -> FontSpec {
    if d.name.is_empty() || d.size <= 0 {
        FontSpec {
            name: "Arial".to_string(),
            size: fallback_size,
            bold: 0,
        }
    } else {
        FontSpec {
            name: d.name.clone(),
            size: d.size,
            bold: i32::from(d.bold != 0),
        }
        .scaled(ui)
    }
}

trait Scaled {
    fn scaled(self, ui: &TextUi) -> Self;
}

impl Scaled for FontSpec {
    /// `adjustFontSize`, as the reference does for the fonts it makes from the language data.
    fn scaled(mut self, ui: &TextUi) -> Self {
        self.size = ui.adjust_font_size(self.size);
        self
    }
}

/// The colour a superweapon countdown is drawn in: its player's, except for a ready power
/// while the flash is on (`m_superweaponFlashDuration` not zero and `m_superweaponUsedFlashColor`
/// false), which shows `m_superweaponFlashColor` (`InGameUI::postDraw`).
pub fn countdown_color(
    igu: &zh_client_core::in_game_ui::InGameUi,
    info: &zh_client_core::in_game_ui::SuperweaponInfo,
) -> u32 {
    if info.ready
        && igu.config.superweapon_flash_duration != 0.0
        && !igu.superweapon_used_flash_color
    {
        igu.config.superweapon_flash_color
    } else {
        info.player_color
    }
}

/// The named timers of `InGameUI::postDraw`: one line each from the configured position (a
/// fraction of the display), going up by the font's height; at 0.5 or more of the width the lines
/// end at the position instead of starting there. A countdown at zero is in the ready font and
/// flashes. The lines come from [`zh_client_core::in_game_ui::InGameUi::update_named_timers`].
pub fn draw_named_timers(
    igu: &zh_client_core::in_game_ui::InGameUi,
    ui: &mut TextUi,
    out: &mut Vec<OverlayQuad>,
) {
    if igu.named_timers.is_empty() || !igu.show_named_timers {
        return;
    }
    let (dw, dh) = ui.display;
    let (px, py) = igu.config.named_timer_position;
    let reverse = px >= 0.5;
    let start_x = (px * dw as f32) as i32;
    let mut y = (py * dh as f32) as i32;
    for info in igu.named_timers.values() {
        let (name, size, bold) = if info.ready_font {
            &igu.config.named_timer_ready_font
        } else {
            &igu.config.named_timer_normal_font
        };
        let font = FontSpec {
            name: name.clone(),
            size: ui.adjust_font_size(*size),
            bold: i32::from(*bold != 0),
        };
        let w = ui.size_of(&font, &info.line, 0).0;
        let x = if reverse { start_x - w } else { start_x };
        let color = argb(igu.named_timer_color(info) as i32);
        let style = TextStyle::new(x, y, color, Some([0.0, 0.0, 0.0, 1.0]));
        ui.draw(&font, &info.line, TextFormat::default(), &style, out);
        y -= ui.size_of(&font, "A", 0).1;
    }
}

/// `InGameUI::postDraw`: the message list (oldest last, from the top left, in the message font
/// with a black shadow of the message's alpha) and the military caption typed so far.
pub fn draw_in_game_ui_text(
    igu: &zh_client_core::in_game_ui::InGameUi,
    ui: &mut TextUi,
    message_position: (i32, i32),
    out: &mut Vec<OverlayQuad>,
) {
    use zh_client_core::in_game_ui::{color_components, MAX_UI_MESSAGES};
    let font = desc_font(&ui.language.message_font.clone(), ui, 12);
    let (x, mut y) = message_position;
    for i in (0..MAX_UI_MESSAGES).rev() {
        let m = &igu.messages[i];
        if !m.shown || m.text.is_empty() {
            continue;
        }
        let (_, _, _, a) = color_components(m.color);
        let drop = [0.0, 0.0, 0.0, f32::from(a) / 255.0];
        let style = TextStyle::new(x, y, argb(m.color as i32), Some(drop));
        ui.draw(&font, &m.text, TextFormat::default(), &style, out);
        y += ui.size_of(&font, "A", 0).1;
    }
    // `InGameUI::postDraw`: the superweapon countdowns, from (0.7, 0.7) of the display down to
    // 0.82 of its height, in the colour of the player who owns the power, or the flash colour
    // on the half of each flash period that a ready power shows it.
    {
        let (dw, dh) = ui.display;
        let font = desc_font(&ui.language.superweapon_countdown_normal_font.clone(), ui, 10);
        let (sx, mut sy) = ((0.7 * dw as f32) as i32, (0.7 * dh as f32) as i32);
        let bottom = (dh as f32 * 0.82) as i32;
        'players: for map in &igu.superweapons {
            for list in map.values() {
                for info in list {
                    if info.hidden_by_script || info.hidden_by_science || info.name.is_empty() {
                        continue;
                    }
                    if sy >= bottom {
                        break 'players;
                    }
                    let name = ui.text.fetch(info.name.trim_end_matches(": ")) + ": ";
                    let color = argb(countdown_color(igu, info) as i32);
                    let drop = Some([0.0, 0.0, 0.0, 1.0]);
                    let style = TextStyle::new(sx, sy, color, drop);
                    ui.draw(&font, &name, TextFormat::default(), &style, out);
                    let (nw, h) = ui.size_of(&font, &name, 0);
                    let style = TextStyle::new(sx + nw, sy, color, drop);
                    ui.draw(&font, &info.time, TextFormat::default(), &style, out);
                    sy += h;
                    if info.shared_n_sync {
                        break;
                    }
                }
            }
        }
    }
    draw_named_timers(igu, ui, out);
    if let Some(s) = &igu.military_subtitle {
        let font = desc_font(&ui.language.military_caption_font.clone(), ui, 12);
        let (_, _, _, a) = color_components(s.color);
        let drop = [0.0, 0.0, 0.0, f32::from(a) / 255.0];
        let mut pos = (s.position.x, s.position.y);
        for line in s.lines.iter().take(s.current_line + 1) {
            let style = TextStyle::new(pos.0, pos.1, argb(s.color as i32), Some(drop));
            ui.draw(&font, line, TextFormat::default(), &style, out);
            pos.1 += ui.size_of(&font, "A", 0).1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ready_superweapon_flashes_between_its_players_colour_and_the_flash_colour() {
        use zh_client_core::in_game_ui::{make_color, InGameUi, InGameUiConfig, SuperweaponInfo};
        let config = InGameUiConfig {
            superweapon_flash_duration: 15.0,
            superweapon_flash_color: make_color(255, 255, 255, 255),
            ..InGameUiConfig::default()
        };
        let mut igu = InGameUi::new(config);
        let mut info = SuperweaponInfo {
            id: zh_common::types::ObjectId(1),
            timestamp: -1,
            hidden_by_script: false,
            hidden_by_science: false,
            ready: false,
            eva_ready_played: false,
            force_update_text: false,
            player_color: 0xff12_3456,
            shared_n_sync: false,
            name: String::new(),
            time: String::new(),
        };
        let flash = igu.config.superweapon_flash_color;
        // `m_superweaponUsedFlashColor` starts true: the player's colour first.
        assert!(igu.superweapon_used_flash_color);
        assert_eq!(countdown_color(&igu, &info), 0xff12_3456);
        info.ready = true;
        assert_eq!(countdown_color(&igu, &info), 0xff12_3456);
        igu.superweapon_used_flash_color = false;
        assert_eq!(countdown_color(&igu, &info), flash);
        // Not ready, or no flashing: the player's colour always.
        info.ready = false;
        assert_eq!(countdown_color(&igu, &info), 0xff12_3456);
        info.ready = true;
        igu.config.superweapon_flash_duration = 0.0;
        assert_eq!(countdown_color(&igu, &info), 0xff12_3456);
    }

    #[test]
    fn a_missing_label_reads_as_the_reference_says() {
        let t = GameText::empty();
        assert_eq!(t.fetch("GUI:Nope"), "MISSING: 'GUI:Nope'");
    }

    #[test]
    fn labels_are_found_without_regard_to_case_and_format_fills_one_conversion() {
        let mut t = GameText::empty();
        t.strings
            .insert("gui:controlbarmoneydisplay".to_string(), "$ %d".to_string());
        assert_eq!(t.get("GUI:ControlBarMoneyDisplay"), Some("$ %d"));
        assert_eq!(
            t.format_one("GUI:ControlBarMoneyDisplay", "$ %d", "1500"),
            "$ 1500"
        );
        assert_eq!(t.format_one("GUI:Other", "Cost: %ls", "5"), "Cost: 5");
    }

    #[test]
    fn font_sizes_scale_with_the_display_as_classic_does() {
        let mut ui = TextUi::bare();
        // 800 wide: no change. 1600 wide at 0.7: 1 + (2 - 1) * 0.7 = 1.7.
        assert_eq!(ui.adjust_font_size(10), 10);
        ui.set_display((1600, 1200));
        assert_eq!(ui.adjust_font_size(10), 17);
        // Classic is capped at 2.
        ui.set_display((8000, 6000));
        assert_eq!(ui.adjust_font_size(10), 20);
    }

    #[test]
    fn messages_draw_newest_last_with_a_shadow_of_their_alpha() {
        let mut ui = TextUi::bare();
        if ui.lib.get("Arial", 12, false).is_none() {
            return;
        }
        let mut igu = zh_client_core::in_game_ui::InGameUi::default();
        igu.add_message_text("first", None, 0);
        igu.add_message_text("second", None, 1);
        let mut out = Vec::new();
        draw_in_game_ui_text(&igu, &mut ui, (10, 10), &mut out);
        // Two messages, a shadow and a text quad for each letter.
        assert_eq!(out.len(), 2 * ("first".len() + "second".len()));
        // The oldest message is drawn first, at the top.
        let top = out.iter().map(|q| q.rect[1]).fold(f32::MAX, f32::min);
        assert!(top >= 10.0 && top < 20.0);
        let lowest = out.iter().map(|q| q.rect[3]).fold(0.0, f32::max);
        assert!(lowest > 10.0 + 14.0, "the second line is lower: {lowest}");
        // A faded message has a faded shadow.
        igu.messages[0].color = zh_client_core::in_game_ui::make_color(255, 255, 255, 51);
        let mut faded = Vec::new();
        draw_in_game_ui_text(&igu, &mut ui, (10, 10), &mut faded);
        assert!(faded.iter().any(|q| (q.color[3] - 0.2).abs() < 0.01));
    }

    #[test]
    fn the_measuring_hooks_answer_with_real_widths() {
        let mut ui = TextUi::bare();
        let mut mgr = WindowManager::new(800, 600);
        let id = mgr.win_create(None, 0, 0, 0, 100, 20);
        let win = mgr.window(id).clone();
        let w = ui.text_width(&win, "Hello");
        // Without a system font the width is 0; with one it is the sum of the spacings.
        if ui.default_font().name == "Arial" && ui.lib.get("Arial", 12, false).is_some() {
            assert!(w > 20, "{w}");
            assert_eq!(w, ui.text_width(&win, "Hello"));
            let spec = ui.default_font();
            let h = GuiHost::font_height(&mut ui, &spec);
            assert!(h >= 14);
            assert_eq!(GuiHost::text_height(&mut ui, "a b c d", 0), h);
            assert_eq!(GuiHost::text_height(&mut ui, "a\nb", 0), 2 * h);
        }
    }

    /// A manager with a root, a list box of the given text rows and a text entry, over a text
    /// engine. `None` without the system font.
    fn gadgets_with_text(
        rows: &[&str],
        entry: &str,
        secret: bool,
    ) -> Option<(WindowManager, TextUi, WinId, WinId)> {
        use zh_client_core::gadget::Callback;
        use zh_client_core::window::{GWS_MOUSE_TRACK, WIN_STATUS_IMAGE};
        let mut ui = TextUi::bare();
        ui.lib.get("Arial", 12, false)?;
        let mut mgr = WindowManager::new(800, 600);
        let root = mgr.win_create(None, WIN_STATUS_ENABLED, 0, 0, 400, 300);
        mgr.window_mut(root).system = Callback::Named("Screen".into());
        let mut gadget = |style: u32, status: u32, rect: (i32, i32, i32, i32), data: GadgetData| {
            let w = mgr.win_create(
                Some(root),
                status | WIN_STATUS_ENABLED,
                rect.0,
                rect.1,
                rect.2,
                rect.3,
            );
            mgr.window_mut(w).style = style;
            mgr.window_mut(w).gadget = data;
            mgr.init_gadget(w, 7);
            w
        };
        let list = gadget(
            GWS_SCROLL_LISTBOX | GWS_MOUSE_TRACK,
            WIN_STATUS_IMAGE,
            (10, 10, 120, 100),
            GadgetData::ListBox(zh_assets::wnd::ListboxData {
                list_length: 20,
                auto_scroll: false,
                scroll_if_at_end: false,
                auto_purge: false,
                scroll_bar: true,
                multi_select: false,
                columns: 1,
                column_width_percentage: Vec::new(),
                force_select: false,
            }),
        );
        let field = gadget(
            GWS_ENTRY_FIELD,
            0,
            (10, 150, 120, 22),
            GadgetData::TextEntry(zh_assets::wnd::EntryData {
                max_text_len: 20,
                secret_text: secret,
                numerical_only: false,
                alpha_numerical_only: false,
                ascii_only: false,
            }),
        );
        for (n, t) in rows.iter().enumerate() {
            mgr.list_box_add_entry_text(&mut ui, list, t, 0xffff_0000, -1, 0, true);
            let _ = n;
        }
        mgr.text_entry_set_text(&mut ui, field, entry);
        for id in [list, field] {
            let c = [0xffff_ffffu32 as i32, 0xff00_0000u32 as i32];
            let w = mgr.window_mut(id);
            w.enabled_text.color = c[0];
            w.enabled_text.border_color = c[1];
        }
        Some((mgr, ui, list, field))
    }

    #[test]
    fn list_box_rows_draw_their_text_in_their_colour_row_below_row() {
        let Some((mgr, mut ui, list, _)) = gadgets_with_text(&["alpha", "beta"], "", false) else {
            return;
        };
        let mut out = Vec::new();
        draw_window_text(&mgr, list, &mut ui, &mut out);
        // A shadow and a text quad for each letter of both rows.
        assert_eq!(out.len(), 2 * ("alpha".len() + "beta".len()));
        // The cell colour (opaque red) is the text colour of the row's letters, the shadow black.
        assert!(out.iter().any(|q| q.color == [1.0, 0.0, 0.0, 1.0]));
        assert!(out.iter().any(|q| q.color == [0.0, 0.0, 0.0, 1.0]));
        // Rows run downwards from the top of the list, starting 5 pixels into the column.
        let tops: Vec<f32> = out.iter().map(|q| q.rect[1]).collect();
        let first = tops[..10].iter().cloned().fold(f32::MAX, f32::min);
        let second = tops[10..].iter().cloned().fold(f32::MAX, f32::min);
        assert!(first >= 9.0 && first < 25.0, "first row at {first}");
        assert!(second > first + 8.0, "second row below the first: {second} vs {first}");
        let left = out.iter().map(|q| q.rect[0]).fold(f32::MAX, f32::min);
        assert!(left >= 14.0, "text starts inside the column: {left}");
        // Nothing for a hidden list.
        let mut mgr = mgr;
        mgr.window_mut(list).status |= WIN_STATUS_HIDDEN;
        let mut none = Vec::new();
        draw_window_text(&mgr, list, &mut ui, &mut none);
        assert!(none.is_empty());
    }

    #[test]
    fn a_combo_box_draws_its_title_at_its_top_left_corner() {
        let Some((mut mgr, mut ui, list, _)) = gadgets_with_text(&[], "", false) else {
            return;
        };
        let root = mgr.window(list).parent.unwrap();
        let combo = mgr.win_create(Some(root), WIN_STATUS_ENABLED, 200, 20, 100, 20);
        mgr.window_mut(combo).style = GWS_COMBO_BOX;
        mgr.window_mut(combo).text = "Pick".into();
        mgr.window_mut(combo).enabled_text.color = 0xffff_ffffu32 as i32;
        mgr.window_mut(combo).enabled_text.border_color = 0xff00_0000u32 as i32;
        let mut out = Vec::new();
        draw_window_text(&mgr, combo, &mut ui, &mut out);
        assert_eq!(out.len(), 2 * 4);
        let left = out.iter().map(|q| q.rect[0]).fold(f32::MAX, f32::min);
        let top = out.iter().map(|q| q.rect[1]).fold(f32::MAX, f32::min);
        assert!((201.0..210.0).contains(&left), "{left}");
        assert!((20.0..30.0).contains(&top), "{top}");
    }

    #[test]
    fn a_text_entry_draws_its_text_a_secret_one_as_asterisks_and_the_caret_blinks_when_focused() {
        let Some((mut mgr, mut ui, _, field)) = gadgets_with_text(&[], "abc", false) else {
            return;
        };
        let mut plain = Vec::new();
        draw_window_text(&mgr, field, &mut ui, &mut plain);
        assert_eq!(plain.len(), 2 * 3, "a shadow and a text quad a letter");
        assert!(plain.iter().all(|q| q.rect[0] >= 14.0), "5 pixels in");
        // Focused: the caret is an extra two pixel wide quad on alternate runs of eight draws.
        mgr.win_set_focus(Some(field), &mut |_, _, _| true);
        let mut carets = 0;
        for _ in 0..16 {
            let mut out = Vec::new();
            draw_window_text(&mgr, field, &mut ui, &mut out);
            if out.len() == plain.len() + 1 {
                let c = out.last().unwrap();
                assert!((c.rect[2] - c.rect[0] - 2.0).abs() < 1e-4);
                carets += 1;
            }
        }
        assert_eq!(carets, 8, "shown on half of the draws");
        let Some((mgr, mut ui, _, secret)) = gadgets_with_text(&[], "abc", true) else {
            return;
        };
        let mut out = Vec::new();
        draw_window_text(&mgr, secret, &mut ui, &mut out);
        assert_eq!(out.len(), 2 * 3);
        // The asterisks are not the letters: their shapes are different quads.
        let shape = |v: &[OverlayQuad]| v.iter().map(|q| (q.rect[2] - q.rect[0]) as i32).collect::<Vec<_>>();
        assert_ne!(shape(&out), shape(&plain));
    }
}

/// `InGameUI::drawFloatingText`: each text at its world position on the screen, drifting up one
/// pixel for every frame it has lived (`FloatingTextMoveUpSpeed`'s default), centred on the
/// position, with a drop shadow of its own alpha.
pub fn draw_floating_text(
    igu: &zh_client_core::in_game_ui::InGameUi,
    ui: &mut TextUi,
    view: &crate::view::TacticalView,
    out: &mut Vec<OverlayQuad>,
) {
    use zh_client_core::in_game_ui::color_components;
    if igu.floating_text.is_empty() {
        return;
    }
    let font = desc_font(&ui.language.drawable_caption_font.clone(), ui, 12);
    for f in &igu.floating_text {
        let Some((x, y)) = view.world_to_screen(f.pos) else {
            continue;
        };
        let (_, _, _, a) = color_components(f.color);
        let drop = [0.0, 0.0, 0.0, f32::from(a) / 255.0];
        let (width, _) = ui.size_of(&font, &f.text, 0);
        let y = y - f.frame_count as i32;
        let style = TextStyle::new(x - width / 2, y, argb(f.color as i32), Some(drop));
        ui.draw(&font, &f.text, TextFormat::default(), &style, out);
    }
}
