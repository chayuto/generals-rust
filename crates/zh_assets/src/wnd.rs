//! `.wnd` UI layout scripts: the grammar of `GameWindowManager::winCreateFromScript`
//! (`vendor/GeneralsX/Core/GameEngine/Source/GameClient/GUI/GameWindowManagerScript.cpp`)
//! read into an AST of windows and their fields.
//!
//! The reader follows the engine's scanner exactly: `File::scanString` words,
//! `readUntilSemicolon` field bodies and `strtok`/`sscanf` field values, in the
//! engine's order. What the engine does at run time with the parsed values (looking up
//! callbacks and fonts, scaling to the display, creating gadgets) is not part of
//! the file and is left to the caller. A value the engine would read from a
//! missing token (a crash there) is an error here; a value it silently drops is
//! kept in [`WndFile::anomalies`].

use std::fmt;

/// `Color`: `GameMakeColor`'s packed ARGB.
pub type Color = i32;
/// `WIN_COLOR_UNDEFINED`: what the script word `TRANSPARENT` gives.
pub const WIN_COLOR_UNDEFINED: Color = 0x00FF_FFFF;
/// `WIN_BUFFER_LENGTH`.
const WIN_BUFFER_LENGTH: usize = 2048;
/// `WIN_STACK_DEPTH`.
const WIN_STACK_DEPTH: usize = 10;
/// `MAX_DRAW_DATA`.
const MAX_DRAW_DATA: usize = 9;
/// `MAX_TEXT_LABEL`.
const MAX_TEXT_LABEL: usize = 128;
/// `NUM_TAB_PANES`.
const NUM_TAB_PANES: usize = 8;

/// `WindowStatusNames`, in bit order.
pub const WINDOW_STATUS_NAMES: [&str; 26] = [
    "ACTIVE",
    "TOGGLE",
    "DRAGABLE",
    "ENABLED",
    "HIDDEN",
    "ABOVE",
    "BELOW",
    "IMAGE",
    "TABSTOP",
    "NOINPUT",
    "NOFOCUS",
    "DESTROYED",
    "BORDER",
    "SMOOTH_TEXT",
    "ONE_LINE",
    "NO_FLUSH",
    "SEE_THRU",
    "RIGHT_CLICK",
    "WRAP_CENTERED",
    "CHECK_LIKE",
    "HOTKEY_TEXT",
    "USE_OVERLAY_STATES",
    "NOT_READY",
    "FLASHING",
    "ALWAYS_COLOR",
    "ON_MOUSE_DOWN",
];

/// `WindowStyleNames`, in bit order.
pub const WINDOW_STYLE_NAMES: [&str; 16] = [
    "PUSHBUTTON",
    "RADIOBUTTON",
    "CHECKBOX",
    "VERTSLIDER",
    "HORZSLIDER",
    "SCROLLLISTBOX",
    "ENTRYFIELD",
    "STATICTEXT",
    "PROGRESSBAR",
    "USER",
    "MOUSETRACK",
    "ANIMATED",
    "TABSTOP",
    "TABCONTROL",
    "TABPANE",
    "COMBOBOX",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WndError(pub String);

impl fmt::Display for WndError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

type Res<T> = Result<T, WndError>;

fn err<T>(msg: impl Into<String>) -> Res<T> {
    Err(WndError(msg.into()))
}

/// `GameMakeColor`.
pub fn make_color(r: u8, g: u8, b: u8, a: u8) -> Color {
    (i32::from(a) << 24) | (i32::from(r) << 16) | (i32::from(g) << 8) | i32::from(b)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenRect {
    pub lo: (i32, i32),
    pub hi: (i32, i32),
    pub creation_resolution: (i32, i32),
}

impl ScreenRect {
    /// `parseScreenRect`'s scaling to a display, before the parent offset:
    /// `(x, y, width, height)`.
    pub fn scaled(&self, display_width: i32, display_height: i32) -> (i32, i32, i32, i32) {
        let xs = display_width as f32 / self.creation_resolution.0 as f32;
        let ys = display_height as f32 / self.creation_resolution.1 as f32;
        let s = |v: i32, k: f32| (v as f32 * k) as i32;
        let (lx, ly) = (s(self.lo.0, xs), s(self.lo.1, ys));
        let (hx, hy) = (s(self.hi.0, xs), s(self.hi.1, ys));
        (lx, ly, hx - lx, hy - ly)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextColors {
    pub enabled: Color,
    pub enabled_border: Color,
    pub disabled: Color,
    pub disabled_border: Color,
    pub hilite: Color,
    pub hilite_border: Color,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrawEntry {
    /// The mapped image's name; `None` for `NoImage`.
    pub image: Option<String>,
    pub color: Color,
    pub border_color: Color,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListboxData {
    pub list_length: i16,
    pub auto_scroll: bool,
    pub scroll_if_at_end: bool,
    pub auto_purge: bool,
    pub scroll_bar: bool,
    pub multi_select: bool,
    pub columns: i16,
    pub column_width_percentage: Vec<i32>,
    pub force_select: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComboBoxData {
    pub is_editable: bool,
    pub max_chars: i32,
    pub max_display: i32,
    pub ascii_only: bool,
    pub letters_and_numbers_only: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryData {
    pub max_text_len: i16,
    pub secret_text: bool,
    pub numerical_only: bool,
    pub alpha_numerical_only: bool,
    pub ascii_only: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabControlData {
    pub tab_orientation: i32,
    pub tab_edge: i32,
    pub tab_width: i32,
    pub tab_height: i32,
    pub tab_count: i32,
    pub pane_border: i32,
    pub sub_pane_disabled: Vec<bool>,
}

/// The `DATA` field of the older script version, read by `parseData` by window type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LegacyData {
    Slider {
        min_val: i32,
        max_val: i32,
    },
    Listbox {
        list_length: i32,
        auto_scroll: i32,
        auto_purge: i32,
        scroll_bar: i32,
        multi_select: i32,
        force_select: i32,
    },
    Entry {
        max_text_len: i32,
        secret_text: bool,
        numerical_only: bool,
        alpha_numerical_only: bool,
        ascii_only: bool,
    },
    StaticText {
        centered: bool,
    },
    RadioButton {
        group: i32,
    },
    /// A window type with no data template.
    None,
}

/// One `NAME = value;` field of a window, in file order.
#[derive(Clone, Debug, PartialEq)]
pub enum Field {
    Name(String),
    /// Bits by [`WINDOW_STATUS_NAMES`].
    Status(u32),
    /// Bits by [`WINDOW_STYLE_NAMES`].
    Style(u32),
    SystemCallback(String),
    InputCallback(String),
    TooltipCallback(String),
    DrawCallback(String),
    Font {
        name: String,
        size: i32,
        bold: i32,
    },
    HeaderTemplate(String),
    ListboxData(ListboxData),
    ComboBoxData(ComboBoxData),
    SliderData {
        min_val: i32,
        max_val: i32,
    },
    RadioButtonData {
        group: i32,
    },
    /// The text label of the tooltip; `None` for the empty `""`.
    TooltipText(Option<String>),
    TooltipDelay(i32),
    /// The text label.
    Text(String),
    TextColor(TextColors),
    StaticTextData {
        centered: bool,
    },
    TextEntryData(EntryData),
    TabControlData(TabControlData),
    /// One of the `...DRAWDATA` fields; `token` names which.
    DrawData {
        token: String,
        entries: Vec<DrawEntry>,
    },
    ImageOffset {
        x: i32,
        y: i32,
    },
    /// `TOOLTIP`: its value is ignored by the engine.
    Tooltip,
    Data(LegacyData),
    /// A word the engine does not know: it skips to the next `;`.
    Unknown {
        token: String,
        value: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    /// `WINDOWTYPE`.
    pub window_type: String,
    pub screen_rect: ScreenRect,
    /// `defTextColor` when the window was read, the start of its text colours.
    pub default_text_color: Color,
    pub fields: Vec<Field>,
    /// Between `CHILD` and `ENDALLCHILDREN`.
    pub children: Vec<Item>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefaultColor {
    Enabled,
    Disabled,
    Hilite,
    Selected,
    Text,
    Background,
}

/// What can stand between windows: the defaults for the windows after them.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    DefaultColor(DefaultColor, Color),
    /// `FONT = ...;` at file level: the engine reads and drops it.
    DefaultFont(String),
    Window(Box<Window>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    pub init: String,
    pub update: String,
    pub shutdown: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WndFile {
    pub version: i32,
    pub layout: Layout,
    pub items: Vec<Item>,
    /// Values the engine reads in a way that loses them: a flag name that is not
    /// one, a number that does not parse, a field cut at the buffer's length, a
    /// word the file level or a child list skips.
    pub anomalies: Vec<String>,
}

impl WndFile {
    /// The windows at file level.
    pub fn windows(&self) -> impl Iterator<Item = &Window> {
        self.items.iter().filter_map(|i| match i {
            Item::Window(w) => Some(&**w),
            _ => None,
        })
    }
}

impl Window {
    pub fn windows(&self) -> impl Iterator<Item = &Window> {
        self.children.iter().filter_map(|i| match i {
            Item::Window(w) => Some(&**w),
            _ => None,
        })
    }

    /// This window and all below it, depth first.
    pub fn count(&self) -> usize {
        1 + self.windows().map(Window::count).sum::<usize>()
    }
}

// ---- the engine's scanners ------------------------------------------------------------

/// `isspace` of the C locale.
fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn text(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

/// `strtok` over a buffer: each call takes its own separators.
struct Tok<'a> {
    buf: &'a [u8],
    at: usize,
}

impl<'a> Tok<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Tok { buf, at: 0 }
    }

    fn next(&mut self, seps: &[u8]) -> Option<&'a [u8]> {
        while self.at < self.buf.len() && seps.contains(&self.buf[self.at]) {
            self.at += 1;
        }
        if self.at >= self.buf.len() {
            return None;
        }
        let start = self.at;
        while self.at < self.buf.len() && !seps.contains(&self.buf[self.at]) {
            self.at += 1;
        }
        let token = &self.buf[start..self.at];
        if self.at < self.buf.len() {
            self.at += 1;
        }
        Some(token)
    }
}

/// `sscanf( s, "%d", &v )`: leading space, a sign and digits; `None` when no digit.
fn sscanf_d(s: &[u8]) -> Option<i32> {
    let mut i = 0;
    while i < s.len() && is_space(s[i]) {
        i += 1;
    }
    let neg = match s.get(i) {
        Some(b'-') => {
            i += 1;
            true
        }
        Some(b'+') => {
            i += 1;
            false
        }
        _ => false,
    };
    let start = i;
    let mut v: i64 = 0;
    while i < s.len() && s[i].is_ascii_digit() {
        v = (v * 10 + i64::from(s[i] - b'0')) & 0xFFFF_FFFF;
        i += 1;
    }
    if i == start {
        return None;
    }
    Some((if neg { -v } else { v }) as i32)
}

/// The script file: `RAMFile::scanString` and `readUntilSemicolon`.
struct Script<'a> {
    data: &'a [u8],
    pos: usize,
    anomalies: Vec<String>,
}

impl<'a> Script<'a> {
    /// `scanString`: the next word, `None` at the end of the file.
    fn scan_string(&mut self) -> Option<&'a [u8]> {
        while self.pos < self.data.len() && is_space(self.data[self.pos]) {
            self.pos += 1;
        }
        if self.pos >= self.data.len() {
            return None;
        }
        let start = self.pos;
        while self.pos < self.data.len() && !is_space(self.data[self.pos]) {
            self.pos += 1;
        }
        Some(&self.data[start..self.pos])
    }

    /// `readUntilSemicolon`: whitespace becomes spaces, leading whitespace is dropped.
    fn read_until_semicolon(&mut self) -> Res<Vec<u8>> {
        let mut out = Vec::new();
        let mut start = true;
        while out.len() < WIN_BUFFER_LENGTH {
            let Some(&b) = self.data.get(self.pos) else {
                return err("file ends inside a field");
            };
            self.pos += 1;
            if is_space(b) {
                if !start {
                    out.push(b' ');
                }
            } else {
                start = false;
                if b == b';' {
                    return Ok(out);
                }
                out.push(b);
            }
        }
        self.anomalies
            .push("field cut at the read buffer's length".into());
        out.truncate(WIN_BUFFER_LENGTH - 1);
        Ok(out)
    }

    fn note(&mut self, msg: String) {
        self.anomalies.push(msg);
    }
}

fn value<'a>(tok: &mut Tok<'a>, seps: &[u8], field: &str) -> Res<&'a [u8]> {
    match tok.next(seps) {
        Some(t) => Ok(t),
        None => err(format!("{field}: value missing")),
    }
}

/// `atoi` of a token the engine does not check.
fn atoi(t: &[u8]) -> i32 {
    sscanf_d(t).unwrap_or(0)
}

const SEPS: &[u8] = b" :,\n\r\t";

/// A `label value` pair read with `SEPS`, the value as an integer.
fn pair_int(tok: &mut Tok, field: &str, notes: &mut Vec<String>) -> Res<i32> {
    value(tok, SEPS, field)?;
    let v = value(tok, SEPS, field)?;
    Ok(scan_int(v, field, notes))
}

/// `scanInt`/`scanShort`/`scanBool`/`scanUnsignedInt`: a token that is no number leaves zero.
fn scan_int(t: &[u8], field: &str, notes: &mut Vec<String>) -> i32 {
    match sscanf_d(t) {
        Some(v) => v,
        None => {
            notes.push(format!("{field}: {:?} is not a number", text(t)));
            0
        }
    }
}

fn pair_bool(tok: &mut Tok, field: &str, notes: &mut Vec<String>) -> Res<bool> {
    Ok(pair_int(tok, field, notes)? != 0)
}

/// The text after the first `"`.
fn after_quote<'a>(buf: &'a [u8], field: &str) -> Res<&'a [u8]> {
    match buf.iter().position(|&b| b == b'"') {
        Some(q) => Ok(&buf[q + 1..]),
        None => err(format!("{field}: no opening quote")),
    }
}

/// The quoted name of a name or callback field: `strtok( ptr, "\"" )`.
fn quoted_name(buf: &[u8], field: &str, notes: &mut Vec<String>) -> Res<String> {
    let rest = after_quote(buf, field)?;
    match Tok::new(rest).next(b"\"") {
        Some(t) => Ok(text(t)),
        None => {
            notes.push(format!("{field}: empty name"));
            Ok(String::new())
        }
    }
}

/// `parseBitString`: names joined with `+`, `NULL` for none.
fn bit_string(buf: &[u8], names: &[&str], field: &str, notes: &mut Vec<String>) -> u32 {
    let buf = &buf[..buf.len().min(255)];
    let mut bits = 0;
    if !buf.starts_with(b"NULL") {
        let mut tok = Tok::new(buf);
        while let Some(t) = tok.next(b"+") {
            let name = text(t);
            match names.iter().position(|n| n.eq_ignore_ascii_case(&name)) {
                Some(i) => bits |= 1 << i,
                None => notes.push(format!("{field}: invalid flag {name:?}")),
            }
        }
    }
    bits
}

fn color4(tok: &mut Tok, field: &str, notes: &mut Vec<String>) -> Res<Color> {
    let mut c = [0u8; 4];
    for v in &mut c {
        *v = scan_int(value(tok, SEPS, field)?, field, notes) as u8;
    }
    Ok(make_color(c[0], c[1], c[2], c[3]))
}

// ---- fields -----------------------------------------------------------------------------

fn parse_field(token: &str, buf: &[u8], notes: &mut Vec<String>) -> Res<Option<Field>> {
    let mut tok = Tok::new(buf);
    let t = &mut tok;
    Ok(Some(match token {
        "NAME" => Field::Name(quoted_name(buf, token, notes)?),
        "STATUS" => Field::Status(bit_string(buf, &WINDOW_STATUS_NAMES, token, notes)),
        "STYLE" => Field::Style(bit_string(buf, &WINDOW_STYLE_NAMES, token, notes)),
        "SYSTEMCALLBACK" => Field::SystemCallback(quoted_name(buf, token, notes)?),
        "INPUTCALLBACK" => Field::InputCallback(quoted_name(buf, token, notes)?),
        "TOOLTIPCALLBACK" => Field::TooltipCallback(quoted_name(buf, token, notes)?),
        "DRAWCALLBACK" => Field::DrawCallback(quoted_name(buf, token, notes)?),
        "HEADERTEMPLATE" => Field::HeaderTemplate(quoted_name(buf, token, notes)?),
        "FONT" => {
            // The label, then the name between quotes up to the closing quote.
            value(t, b" ,\n\r\t", token)?;
            let rest = after_quote(buf, token)?;
            let mut t = Tok::new(rest);
            let name = text(value(&mut t, b":,\n\r\t\"", token)?);
            let seps = b" ,\n\r\t";
            value(&mut t, seps, token)?;
            let size = scan_int(value(&mut t, seps, token)?, token, notes);
            value(&mut t, seps, token)?;
            let bold = scan_int(value(&mut t, seps, token)?, token, notes);
            Field::Font { name, size, bold }
        }
        "LISTBOXDATA" => {
            value(t, SEPS, token)?;
            let list_length = scan_int(value(t, SEPS, token)?, token, notes) as i16;
            let auto_scroll = pair_bool(t, token, notes)?;
            let label = value(t, SEPS, token)?;
            let scroll_if_at_end = if label.eq_ignore_ascii_case(b"ScrollIfAtEnd") {
                let v = scan_int(value(t, SEPS, token)?, token, notes) != 0;
                value(t, SEPS, token)?;
                v
            } else {
                false
            };
            let auto_purge = scan_int(value(t, SEPS, token)?, token, notes) != 0;
            let scroll_bar = pair_bool(t, token, notes)?;
            let multi_select = pair_bool(t, token, notes)?;
            let columns = pair_int(t, token, notes)? as i16;
            let mut column_width_percentage = Vec::new();
            if columns > 1 {
                for _ in 0..columns {
                    column_width_percentage.push(pair_int(t, token, notes)?);
                }
            }
            let force_select = pair_bool(t, token, notes)?;
            Field::ListboxData(ListboxData {
                list_length,
                auto_scroll,
                scroll_if_at_end,
                auto_purge,
                scroll_bar,
                multi_select,
                columns,
                column_width_percentage,
                force_select,
            })
        }
        "COMBOBOXDATA" => {
            value(t, SEPS, token)?;
            let is_editable = scan_int(value(t, SEPS, token)?, token, notes) != 0;
            Field::ComboBoxData(ComboBoxData {
                is_editable,
                max_chars: pair_int(t, token, notes)?,
                max_display: pair_int(t, token, notes)?,
                ascii_only: pair_bool(t, token, notes)?,
                letters_and_numbers_only: pair_bool(t, token, notes)?,
            })
        }
        "SLIDERDATA" => Field::SliderData {
            min_val: pair_int(t, token, notes)?,
            max_val: pair_int(t, token, notes)?,
        },
        "RADIOBUTTONDATA" => Field::RadioButtonData {
            group: pair_int(t, token, notes)?,
        },
        "TOOLTIPTEXT" => {
            let rest = after_quote(buf, token)?;
            if rest.len() == 1 {
                Field::TooltipText(None)
            } else {
                match Tok::new(rest).next(b"\n\r\t\"") {
                    Some(c) if c.len() >= MAX_TEXT_LABEL => {
                        return err("TOOLTIPTEXT: label too long")
                    }
                    Some(c) => Field::TooltipText(Some(text(c))),
                    None => return err("TOOLTIPTEXT: no label"),
                }
            }
        }
        "TOOLTIPDELAY" => Field::TooltipDelay(scan_int(value(t, SEPS, token)?, token, notes)),
        "TEXT" => {
            let rest = after_quote(buf, token)?;
            match Tok::new(rest).next(b"\n\r\t\"") {
                Some(c) if c.len() >= MAX_TEXT_LABEL => return err("TEXT: label too long"),
                Some(c) => Field::Text(text(c)),
                None => return err("TEXT: no label"),
            }
        }
        "TEXTCOLOR" => {
            let mut states = [0; 6];
            for i in 0..3 {
                value(t, SEPS, token)?;
                states[2 * i] = color4(t, token, notes)?;
                value(t, SEPS, token)?;
                states[2 * i + 1] = color4(t, token, notes)?;
            }
            Field::TextColor(TextColors {
                enabled: states[0],
                enabled_border: states[1],
                disabled: states[2],
                disabled_border: states[3],
                hilite: states[4],
                hilite_border: states[5],
            })
        }
        "STATICTEXTDATA" => Field::StaticTextData {
            centered: pair_bool(t, token, notes)?,
        },
        "TEXTENTRYDATA" => Field::TextEntryData(EntryData {
            max_text_len: pair_int(t, token, notes)? as i16,
            secret_text: pair_bool(t, token, notes)?,
            numerical_only: pair_bool(t, token, notes)?,
            alpha_numerical_only: pair_bool(t, token, notes)?,
            ascii_only: pair_bool(t, token, notes)?,
        }),
        "TABCONTROLDATA" => {
            let mut d = TabControlData {
                tab_orientation: pair_int(t, token, notes)?,
                tab_edge: pair_int(t, token, notes)?,
                tab_width: pair_int(t, token, notes)?,
                tab_height: pair_int(t, token, notes)?,
                tab_count: pair_int(t, token, notes)?,
                pane_border: pair_int(t, token, notes)?,
                sub_pane_disabled: Vec::new(),
            };
            let entries = pair_int(t, token, notes)?;
            if !(0..=NUM_TAB_PANES as i32).contains(&entries) {
                return err("TABCONTROLDATA: more panes than the engine's array");
            }
            for _ in 0..entries {
                d.sub_pane_disabled
                    .push(scan_int(value(t, SEPS, token)?, token, notes) != 0);
            }
            Field::TabControlData(d)
        }
        "IMAGEOFFSET" => {
            let seps = b" \t\n\r";
            Field::ImageOffset {
                x: atoi(value(t, seps, token)?),
                y: atoi(value(t, seps, token)?),
            }
        }
        "TOOLTIP" => Field::Tooltip,
        _ if DRAW_DATA_TOKENS.contains(&token) => {
            let mut entries = Vec::new();
            let mut tok = Tok::new(buf);
            'entries: for _ in 0..MAX_DRAW_DATA {
                let t = &mut tok;
                macro_rules! next {
                    () => {
                        match t.next(SEPS) {
                            Some(v) => v,
                            None => break 'entries,
                        }
                    };
                }
                next!();
                let image = next!();
                let image = if image == b"NoImage" {
                    None
                } else {
                    Some(text(image))
                };
                next!();
                let mut c = [0u8; 4];
                for v in &mut c {
                    *v = scan_int(next!(), token, notes) as u8;
                }
                let color = make_color(c[0], c[1], c[2], c[3]);
                next!();
                for v in &mut c {
                    *v = scan_int(next!(), token, notes) as u8;
                }
                let border_color = make_color(c[0], c[1], c[2], c[3]);
                entries.push(DrawEntry {
                    image,
                    color,
                    border_color,
                });
            }
            Field::DrawData {
                token: token.to_string(),
                entries,
            }
        }
        _ => return Ok(None),
    }))
}

const DRAW_DATA_TOKENS: [&str; 24] = [
    "ENABLEDDRAWDATA",
    "DISABLEDDRAWDATA",
    "HILITEDRAWDATA",
    "LISTBOXENABLEDUPBUTTONDRAWDATA",
    "LISTBOXENABLEDDOWNBUTTONDRAWDATA",
    "LISTBOXENABLEDSLIDERDRAWDATA",
    "LISTBOXDISABLEDUPBUTTONDRAWDATA",
    "LISTBOXDISABLEDDOWNBUTTONDRAWDATA",
    "LISTBOXDISABLEDSLIDERDRAWDATA",
    "LISTBOXHILITEUPBUTTONDRAWDATA",
    "LISTBOXHILITEDOWNBUTTONDRAWDATA",
    "LISTBOXHILITESLIDERDRAWDATA",
    "SLIDERTHUMBENABLEDDRAWDATA",
    "SLIDERTHUMBDISABLEDDRAWDATA",
    "SLIDERTHUMBHILITEDRAWDATA",
    "COMBOBOXDROPDOWNBUTTONENABLEDDRAWDATA",
    "COMBOBOXDROPDOWNBUTTONDISABLEDDRAWDATA",
    "COMBOBOXDROPDOWNBUTTONHILITEDRAWDATA",
    "COMBOBOXEDITBOXENABLEDDRAWDATA",
    "COMBOBOXEDITBOXDISABLEDDRAWDATA",
    "COMBOBOXEDITBOXHILITEDRAWDATA",
    "COMBOBOXLISTBOXENABLEDDRAWDATA",
    "COMBOBOXLISTBOXDISABLEDDRAWDATA",
    "COMBOBOXLISTBOXHILITEDRAWDATA",
];

/// `parseData`: the `DATA` field by window type.
fn parse_data(window_type: &str, buf: &[u8]) -> LegacyData {
    let seps = b" \t\n\r";
    let mut t = Tok::new(buf);
    let mut next = || t.next(seps).map(atoi);
    match window_type {
        "VERTSLIDER" | "HORZSLIDER" => LegacyData::Slider {
            min_val: next().unwrap_or(0),
            max_val: next().unwrap_or(0),
        },
        "SCROLLLISTBOX" => LegacyData::Listbox {
            list_length: next().unwrap_or(0),
            auto_scroll: next().unwrap_or(0),
            auto_purge: next().unwrap_or(0),
            scroll_bar: next().unwrap_or(0),
            multi_select: next().unwrap_or(0),
            force_select: next().unwrap_or(0),
        },
        "ENTRYFIELD" => {
            let max_text_len = next().unwrap_or(0);
            next();
            let secret_text = next().is_some_and(|v| v != 0);
            let (numerical_only, alpha_numerical_only, ascii_only) = match next() {
                Some(v) => (v == 1, v == 2, v == 3),
                None => (false, false, false),
            };
            LegacyData::Entry {
                max_text_len,
                secret_text,
                numerical_only,
                alpha_numerical_only,
                ascii_only,
            }
        }
        "STATICTEXT" => LegacyData::StaticText {
            centered: next().unwrap_or(0) != 0,
        },
        "RADIOBUTTON" => LegacyData::RadioButton {
            group: next().unwrap_or(0),
        },
        _ => LegacyData::None,
    }
}

// ---- windows ----------------------------------------------------------------------------

struct Parser<'a> {
    s: Script<'a>,
    /// `defTextColor`.
    text_color: Color,
    depth: usize,
}

impl<'a> Parser<'a> {
    /// `parseDefaultColor`: the `=`, then `TRANSPARENT` or three components.
    fn default_color(&mut self) -> Res<Color> {
        self.s.scan_string();
        let buf = self.s.read_until_semicolon()?;
        if buf == b"TRANSPARENT" {
            return Ok(WIN_COLOR_UNDEFINED);
        }
        let mut t = Tok::new(&buf);
        let seps = b" \t\n\r";
        let mut c = [0u8; 3];
        for v in &mut c {
            *v = atoi(value(&mut t, seps, "default colour")?) as u8;
        }
        Ok(make_color(c[0], c[1], c[2], 255))
    }

    /// The default-colour words shared by the file level and child lists.
    fn default_color_word(&mut self, word: &[u8]) -> Res<Option<Item>> {
        let kind = match word {
            b"ENABLEDCOLOR" => DefaultColor::Enabled,
            b"DISABLEDCOLOR" => DefaultColor::Disabled,
            b"HILITECOLOR" => DefaultColor::Hilite,
            b"SELECTEDCOLOR" => DefaultColor::Selected,
            b"TEXTCOLOR" => DefaultColor::Text,
            _ => return Ok(None),
        };
        let color = self.default_color()?;
        if kind == DefaultColor::Text {
            self.text_color = color;
        }
        Ok(Some(Item::DefaultColor(kind, color)))
    }

    /// `parseChildWindows`.
    fn children(&mut self) -> Res<Vec<Item>> {
        let mut items = Vec::new();
        if self.depth + 1 >= WIN_STACK_DEPTH {
            self.s
                .note("window nesting beyond the engine's stack".into());
        }
        self.depth += 1;
        while let Some(word) = self.s.scan_string() {
            if word == b"ENDALLCHILDREN" || word == b"END" {
                break;
            }
            if let Some(item) = self.default_color_word(word)? {
                items.push(item);
            } else if word == b"WINDOW" {
                items.push(Item::Window(Box::new(self.window()?)));
            }
        }
        self.depth -= 1;
        Ok(items)
    }

    /// `parseWindow`.
    fn window(&mut self) -> Res<Window> {
        let default_text_color = self.text_color;
        let buf = self.s.read_until_semicolon()?;
        let mut t = Tok::new(&buf);
        let seps = b" =;\n\r\t";
        if value(&mut t, seps, "WINDOWTYPE")? != b"WINDOWTYPE" {
            return err("window does not start with WINDOWTYPE");
        }
        let window_type = text(&value(&mut t, seps, "WINDOWTYPE")?[..]);
        let window_type: String = window_type.chars().take(63).collect();

        let buf = self.s.read_until_semicolon()?;
        let mut t = Tok::new(&buf);
        if value(&mut t, seps, "SCREENRECT")? != b"SCREENRECT" {
            return err("window has no SCREENRECT");
        }
        let seps = b" ,:=\n\r\t";
        let mut n = [0i32; 6];
        // UPPERLEFT x y, BOTTOMRIGHT x y, CREATIONRESOLUTION x y: a label then two values.
        let mut notes = Vec::new();
        for pair in 0..3 {
            value(&mut t, seps, "SCREENRECT")?;
            n[2 * pair] = scan_int(value(&mut t, seps, "SCREENRECT")?, "SCREENRECT", &mut notes);
            n[2 * pair + 1] =
                scan_int(value(&mut t, seps, "SCREENRECT")?, "SCREENRECT", &mut notes);
        }
        self.s.anomalies.append(&mut notes);
        let screen_rect = ScreenRect {
            lo: (n[0], n[1]),
            hi: (n[2], n[3]),
            creation_resolution: (n[4], n[5]),
        };

        let mut window = Window {
            window_type,
            screen_rect,
            default_text_color,
            fields: Vec::new(),
            children: Vec::new(),
        };
        loop {
            let Some(word) = self.s.scan_string() else {
                return err("file ends inside a window");
            };
            let token = text(word);
            if token == "DATA" || token == "END" || token == "CHILD" {
                match token.as_str() {
                    "DATA" => {
                        self.s.scan_string();
                        let buf = self.s.read_until_semicolon()?;
                        window
                            .fields
                            .push(Field::Data(parse_data(&window.window_type, &buf)));
                    }
                    "END" => return Ok(window),
                    _ => {
                        let mut kids = self.children()?;
                        window.children.append(&mut kids);
                    }
                }
                continue;
            }
            // Fields of the table take the `=` word and then their body; anything
            // else skips to its semicolon.
            if is_field_word(&token) {
                self.s.scan_string();
                let buf = self.s.read_until_semicolon()?;
                let mut notes = Vec::new();
                let field = parse_field(&token, &buf, &mut notes)?;
                self.s.anomalies.append(&mut notes);
                match field {
                    Some(f) => window.fields.push(f),
                    None => return err(format!("{token}: not a field")),
                }
            } else {
                let buf = self.s.read_until_semicolon()?;
                window.fields.push(Field::Unknown {
                    token,
                    value: text(&buf),
                });
            }
        }
    }
}

/// The names of `gameWindowFieldList`.
fn is_field_word(t: &str) -> bool {
    matches!(
        t,
        "NAME"
            | "STATUS"
            | "STYLE"
            | "SYSTEMCALLBACK"
            | "INPUTCALLBACK"
            | "TOOLTIPCALLBACK"
            | "DRAWCALLBACK"
            | "FONT"
            | "HEADERTEMPLATE"
            | "LISTBOXDATA"
            | "COMBOBOXDATA"
            | "SLIDERDATA"
            | "RADIOBUTTONDATA"
            | "TOOLTIPTEXT"
            | "TOOLTIPDELAY"
            | "TEXT"
            | "TEXTCOLOR"
            | "STATICTEXTDATA"
            | "TEXTENTRYDATA"
            | "TABCONTROLDATA"
            | "IMAGEOFFSET"
            | "TOOLTIP"
    ) || DRAW_DATA_TOKENS.contains(&t)
}

/// `GameWindowManager::winCreateFromScript`, up to the windows themselves.
pub fn parse(data: &[u8]) -> Res<WndFile> {
    let mut p = Parser {
        s: Script {
            data,
            pos: 0,
            anomalies: Vec::new(),
        },
        text_color: 0,
        depth: 0,
    };
    // `read( nullptr, strlen( "FILE_VERSION = " ) )`, `scanInt`, `nextLine`.
    p.s.pos = "FILE_VERSION = ".len().min(data.len());
    while p.s.pos < data.len() && !data[p.s.pos].is_ascii_digit() && data[p.s.pos] != b'-' {
        p.s.pos += 1;
    }
    let start = p.s.pos;
    if p.s.pos < data.len() {
        p.s.pos += 1;
        while p.s.pos < data.len() && data[p.s.pos].is_ascii_digit() {
            p.s.pos += 1;
        }
    }
    let version = atoi(&data[start..p.s.pos]);
    while p.s.pos < data.len() && data[p.s.pos] != b'\n' {
        p.s.pos += 1;
    }
    p.s.pos = (p.s.pos + 1).min(data.len());

    let mut layout = Layout {
        init: "[None]".into(),
        update: "[None]".into(),
        shutdown: "[None]".into(),
    };
    if version >= 2 {
        layout = Layout::default();
        if p.s.scan_string() != Some(b"STARTLAYOUTBLOCK") {
            return err("no STARTLAYOUTBLOCK");
        }
        loop {
            let Some(word) = p.s.scan_string() else {
                return err("file ends inside the layout block");
            };
            if word == b"ENDLAYOUTBLOCK" {
                break;
            }
            let slot = match word {
                b"LAYOUTINIT" => &mut layout.init,
                b"LAYOUTUPDATE" => &mut layout.update,
                b"LAYOUTSHUTDOWN" => &mut layout.shutdown,
                _ => continue,
            };
            let buf = p.s.read_until_semicolon()?;
            if let Some(n) = Tok::new(&buf).next(b" =") {
                *slot = text(Tok::new(n).next(b" \n\r\t").unwrap_or(b""));
            }
        }
    }

    let mut items = Vec::new();
    while let Some(word) = p.s.scan_string() {
        if word == b"END" {
            continue;
        }
        if let Some(item) = p.default_color_word(word)? {
            items.push(item);
        } else if word == b"BACKGROUNDCOLOR" {
            let c = p.default_color()?;
            items.push(Item::DefaultColor(DefaultColor::Background, c));
        } else if word == b"FONT" {
            p.s.scan_string();
            let buf = p.s.read_until_semicolon()?;
            items.push(Item::DefaultFont(text(&buf)));
        } else if word == b"WINDOW" {
            items.push(Item::Window(Box::new(p.window()?)));
        } else {
            p.s.note(format!("file level word {:?} skipped", text(word)));
        }
    }
    Ok(WndFile {
        version,
        layout,
        items,
        anomalies: p.s.anomalies,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"FILE_VERSION = 2;
STARTLAYOUTBLOCK
  LAYOUTINIT = MenuInit;
  LAYOUTUPDATE = [None];
  LAYOUTSHUTDOWN = MenuShutdown;
ENDLAYOUTBLOCK
WINDOW
  WINDOWTYPE = USER;
  SCREENRECT = UPPERLEFT: 0 0,
               BOTTOMRIGHT: 799 599,
               CREATIONRESOLUTION: 800 600;
  NAME = "Menu.wnd:Root";
  STATUS = ENABLED+IMAGE;
  STYLE = USER;
  FONT = NAME: "Times New Roman", SIZE: 14, BOLD: 1;
  TEXTCOLOR = ENABLED:  1 2 3 4, ENABLEDBORDER:  5 6 7 8,
              DISABLED: 9 10 11 12, DISABLEDBORDER: 13 14 15 16,
              HILITE:   17 18 19 20, HILITEBORDER:   21 22 23 24;
  ENABLEDDRAWDATA = IMAGE: NoImage, COLOR: 2 2 2 126, BORDERCOLOR: 2 2 2 0,
                    IMAGE: Pic, COLOR: 1 1 1 1, BORDERCOLOR: 0 0 0 0;
  CHILD
  WINDOW
    WINDOWTYPE = PUSHBUTTON;
    SCREENRECT = UPPERLEFT: 10 20, BOTTOMRIGHT: 110 70, CREATIONRESOLUTION: 800 600;
    NAME = "Menu.wnd:Button";
    TEXT = "GUI:Go";
  END
  ENDALLCHILDREN
END
"#;

    #[test]
    fn a_window_with_a_child() {
        let f = parse(SAMPLE.as_bytes()).unwrap();
        assert_eq!(f.version, 2);
        assert_eq!(f.layout.init, "MenuInit");
        assert_eq!(f.layout.shutdown, "MenuShutdown");
        assert!(f.anomalies.is_empty(), "{:?}", f.anomalies);
        let w = f.windows().next().unwrap();
        assert_eq!(w.window_type, "USER");
        assert_eq!(w.screen_rect.hi, (799, 599));
        assert_eq!(w.count(), 2);
        assert_eq!(w.fields[0], Field::Name("Menu.wnd:Root".into()));
        assert_eq!(w.fields[1], Field::Status(0b1000_1000));
        assert!(
            matches!(&w.fields[3], Field::Font { name, size: 14, bold: 1 } if name == "Times New Roman")
        );
        let Field::TextColor(c) = &w.fields[4] else {
            panic!()
        };
        assert_eq!(c.hilite_border, make_color(21, 22, 23, 24));
        let Field::DrawData { entries, .. } = &w.fields[5] else {
            panic!()
        };
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].image.as_deref(), Some("Pic"));
        let child = w.windows().next().unwrap();
        assert_eq!(child.fields[1], Field::Text("GUI:Go".into()));
        assert_eq!(w.screen_rect.scaled(1600, 1200), (0, 0, 1598, 1198));
    }

    #[test]
    fn a_field_that_cannot_be_read_is_an_error() {
        let bad = SAMPLE.replace("TEXT = \"GUI:Go\";", "TEXT = \"\";");
        assert!(parse(bad.as_bytes()).is_err());
        let cut = &SAMPLE[..SAMPLE.len() - 30];
        assert!(parse(cut.as_bytes()).is_err());
    }
}
