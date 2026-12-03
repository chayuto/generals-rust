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
    FontSpec, GadgetData, GameWindow, WinId, WindowManager, GWS_CHECK_BOX, GWS_PUSH_BUTTON,
    GWS_RADIO_BUTTON, GWS_STATIC_TEXT, WIN_STATE_HILITED, WIN_STATUS_ENABLED, WIN_STATUS_HIDDEN,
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
    let mut stack: Vec<WinId> = mgr.top_level().to_vec();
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
    } else if w.style & (GWS_PUSH_BUTTON | GWS_RADIO_BUTTON | GWS_CHECK_BOX) != 0 {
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
    } else {
        let (tw, th) = ui.size_of(&spec, &text, 0);
        (x, y) = (ox + sw / 2 - tw / 2, oy + sh / 2 - th / 2);
    }
    style.x = x;
    style.y = y;
    ui.draw(&spec, &text, fmt, &style, out);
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
}
