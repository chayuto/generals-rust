//! Text for the 2D overlay: the font library, glyph atlas, measuring and drawing of
//! `DisplayString` (`docs/CLIENT_ARCHITECTURE_PLAN.md`, text slice).
//!
//! The reference draws text through `DisplayString`/`W3DDisplayString`, which hands a string to
//! `Render2DSentenceClass` (`vendor/GeneralsX/Core/Libraries/Source/WWVegas/WW3D2/render2dsentence.cpp`)
//! and a `FontCharsClass` made by `W3DFontLibrary::loadFontData`
//! (`vendor/GeneralsX/Core/GameEngineDevice/Source/W3DDevice/GameClient/GUI/W3DGameFont.cpp`).
//! This module follows the non-Windows `FontCharsClass::Create_Freetype_Font` path:
//!
//! * the pixel height of a font is `FT_MulDiv(pointSize, 96, 72)`, rounded to nearest;
//! * the character height is `ceil(ascent) + ceil(descent)` of the face at that size, and a glyph
//!   bitmap sits with its baseline `ascent` pixels under the top of the cell;
//! * a character's spacing is the larger of its advance and its bitmap extent (`bitmap_left +
//!   width`), one more for `W`; the pixel overlap is 0 on this path, so the extra overlap added
//!   to a string's width is 0 too;
//! * the font name `Generals` is Arial.
//!
//! Where the reference opens a system font through fontconfig, the library looks in the macOS
//! font folders, and tries the requested name, then Arial, then Helvetica. Glyphs are rasterised
//! by `fontdue` (approved for this crate, owner decision 2026-12-03) and kept in one atlas
//! texture that the overlay draws as white quads with the coverage in alpha, so the quad colour
//! is the text colour. `fontdue` does not hint, so a glyph's advance is rounded where FreeType
//! would have hinted it: widths can differ from the reference by a pixel on some letters.
//!
//! Not ported: the sentence of the reference is built in 4-bit textures of at most 2048 pixels,
//! and a string wider than its texture is split into chunks; the chunks add up to the same
//! widths, so the split is not reproduced. `Build_Sentence_Centered` (wrapped text centred line
//! by line) is approximated by centring each line of the left-aligned layout.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::atlas::Image;
use crate::overlay::OverlayQuad;

/// The texture id the glyph atlas is drawn under in the overlay.
pub const TEXT_ATLAS_ID: u64 = 0x7e47_0000_0000_0001;
/// The side of the glyph atlas, in pixels.
pub const ATLAS_SIZE: u32 = 1024;

/// The font folders of macOS, in the order they are searched.
pub const MAC_FONT_DIRS: [&str; 4] = [
    "/System/Library/Fonts/Supplemental",
    "/System/Library/Fonts",
    "/Library/Fonts",
    "~/Library/Fonts",
];

/// Where Windows names a family's files in the old short form: the family, its regular file and its
/// bold one. Other families are looked up by name, as on macOS.
const WINDOWS_FONT_FILES: [(&str, &str, &str); 9] = [
    ("arial", "arial.ttf", "arialbd.ttf"),
    ("arial narrow", "arialn.ttf", "arialnb.ttf"),
    ("courier new", "cour.ttf", "courbd.ttf"),
    ("georgia", "georgia.ttf", "georgiab.ttf"),
    ("tahoma", "tahoma.ttf", "tahomabd.ttf"),
    ("times new roman", "times.ttf", "timesbd.ttf"),
    ("trebuchet ms", "trebuc.ttf", "trebucbd.ttf"),
    ("verdana", "verdana.ttf", "verdanab.ttf"),
    ("arial unicode ms", "arialuni.ttf", "arialuni.ttf"),
];

/// The font folders of Windows: the system's, then the user's own.
fn windows_font_dirs(env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let windows = env("WINDIR")
        .or_else(|| env("SystemRoot"))
        .unwrap_or_else(|| "C:\\Windows".to_owned());
    let mut dirs = vec![Path::new(&windows).join("Fonts")];
    if let Some(local) = env("LOCALAPPDATA") {
        dirs.push(
            Path::new(&local)
                .join("Microsoft")
                .join("Windows")
                .join("Fonts"),
        );
    }
    dirs
}

/// `FT_MulDiv(pointSize, 96, 72)`: the pixel height the reference gives a point size.
pub fn pixel_height(point_size: i32) -> i32 {
    (point_size * 96 + 36) / 72
}

/// A font of the library: a face at a point size, bold or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FontId(usize);

struct Face {
    font: Arc<fontdue::Font>,
    name: String,
    point_size: i32,
    bold: bool,
    /// The bold weight is faked, because the family has no bold file.
    synthetic_bold: bool,
    px: f32,
    ascent: i32,
    height: i32,
}

#[derive(Clone, Copy, Debug)]
struct Glyph {
    /// The glyph's rectangle in the atlas.
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    /// Where the bitmap sits against the pen, in pixels right and down from the cell's top left.
    left: i32,
    top: i32,
}

/// How a string is laid out (`DisplayString` setters).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextFormat {
    /// `setWordWrap`: 0 for none.
    pub word_wrap: i32,
    /// `setWordWrapCentered`.
    pub centered: bool,
    /// `setUseHotkey`: `&` marks the hot key character.
    pub hotkey: bool,
    /// `TheGlobalLanguageData->m_useHardWrap`: a word wider than the line breaks too.
    pub hard_wrap: bool,
}

/// One drawn string (`DisplayString::draw` with its clip region).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub x: i32,
    pub y: i32,
    pub color: [f32; 4],
    /// The shadow colour: `None`, or an alpha of 0, draws no shadow.
    pub drop_color: Option<[f32; 4]>,
    /// `draw( x, y, color, dropColor, xDrop, yDrop )`: 1, 1 by default.
    pub drop_offset: (i32, i32),
    /// `setClipRegion`: left, top, right, bottom.
    pub clip: Option<[i32; 4]>,
    /// The colour of the hot key character (`setUseHotkey`'s colour).
    pub hotkey_color: [f32; 4],
}

impl TextStyle {
    /// Text at a position with the drop shadow the window gadgets draw.
    pub fn new(x: i32, y: i32, color: [f32; 4], drop_color: Option<[f32; 4]>) -> Self {
        Self {
            x,
            y,
            color,
            drop_color,
            drop_offset: (1, 1),
            clip: None,
            hotkey_color: [1.0; 4],
        }
    }
}

struct Placed {
    ch: char,
    x: i32,
    y: i32,
    /// `false` for the hot key character, which the hot key string draws.
    blit: bool,
}

/// The result of laying out a string.
struct Layout {
    glyphs: Vec<Placed>,
    hotkey: Option<(i32, i32, char)>,
    width: i32,
    height: i32,
}

/// The fonts, the glyphs rasterised so far and their atlas.
pub struct FontLibrary {
    /// `(lowercase file name, path)` of every font file found.
    files: Vec<(String, PathBuf)>,
    loaded: BTreeMap<(PathBuf, u32), Option<Arc<fontdue::Font>>>,
    faces: Vec<Face>,
    keys: BTreeMap<(String, i32, bool), Option<FontId>>,
    glyphs: BTreeMap<(usize, char), Option<Glyph>>,
    spacing: BTreeMap<(usize, char), i32>,
    atlas: Image,
    version: u32,
    pen: (u32, u32, u32),
}

impl Default for FontLibrary {
    fn default() -> Self {
        Self::new()
    }
}

fn expand(dir: &str) -> PathBuf {
    match dir.strip_prefix("~/") {
        Some(rest) => match std::env::var_os("HOME") {
            Some(home) => Path::new(&home).join(rest),
            None => PathBuf::from(dir),
        },
        None => PathBuf::from(dir),
    }
}

impl FontLibrary {
    /// A library over the system's font folders (the macOS ones off Windows).
    pub fn new() -> Self {
        if cfg!(windows) {
            return Self::with_dirs(windows_font_dirs(&|name| std::env::var(name).ok()));
        }
        Self::with_dirs(MAC_FONT_DIRS.iter().map(|d| expand(d)).collect())
    }

    /// A library over the given folders, searched in order.
    pub fn with_dirs(dirs: Vec<PathBuf>) -> Self {
        let mut files = Vec::new();
        for dir in dirs {
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut found: Vec<(String, PathBuf)> = rd
                .filter_map(|e| e.ok())
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().to_lowercase();
                    Some((name, e.path()))
                })
                .collect();
            found.sort();
            files.extend(found);
        }
        Self {
            files,
            loaded: BTreeMap::new(),
            faces: Vec::new(),
            keys: BTreeMap::new(),
            glyphs: BTreeMap::new(),
            spacing: BTreeMap::new(),
            atlas: Image {
                width: ATLAS_SIZE,
                height: ATLAS_SIZE,
                rgba: vec![0; (ATLAS_SIZE * ATLAS_SIZE * 4) as usize],
            },
            version: 0,
            pen: (1, 1, 0),
        }
    }

    fn find_file(&self, file: &str) -> Option<&PathBuf> {
        let lower = file.to_lowercase();
        self.files.iter().find(|(n, _)| *n == lower).map(|(_, p)| p)
    }

    fn load(&mut self, path: &Path, index: u32) -> Option<Arc<fontdue::Font>> {
        self.loaded
            .entry((path.to_path_buf(), index))
            .or_insert_with(|| {
                let bytes = std::fs::read(path).ok()?;
                let settings = fontdue::FontSettings {
                    collection_index: index,
                    ..Default::default()
                };
                fontdue::Font::from_bytes(bytes, settings).ok().map(Arc::new)
            })
            .clone()
    }

    /// The font file of a family: the bold file when `bold` is asked and one exists (the second
    /// result is `true` when the regular file stands in for it).
    fn family_file(&mut self, family: &str, bold: bool) -> Option<(Arc<fontdue::Font>, bool)> {
        let mut regular: Option<Arc<fontdue::Font>> = None;
        let mut candidates: Vec<String> = Vec::new();
        let short = WINDOWS_FONT_FILES
            .iter()
            .find(|(name, _, _)| name.eq_ignore_ascii_case(family));
        if bold {
            candidates.extend(short.map(|(_, _, file)| (*file).to_owned()));
            candidates.push(format!("{family} Bold.ttf"));
            candidates.push(format!("{family}-Bold.ttf"));
            candidates.push(format!("{family} Bold.otf"));
        }
        for c in candidates {
            if let Some(p) = self.find_file(&c).cloned() {
                if let Some(f) = self.load(&p, 0) {
                    return Some((f, false));
                }
            }
        }
        if let Some(p) = short.and_then(|(_, file, _)| self.find_file(file)).cloned() {
            if let Some(f) = self.load(&p, 0) {
                return Some((f, bold));
            }
        }
        for ext in ["ttf", "otf", "ttc"] {
            let Some(p) = self.find_file(&format!("{family}.{ext}")).cloned() else {
                continue;
            };
            if ext == "ttc" {
                // A collection: the bold face is a member whose name says so.
                let mut first: Option<Arc<fontdue::Font>> = None;
                for i in 0..12 {
                    let Some(f) = self.load(&p, i) else { break };
                    let name = f.name().unwrap_or("").to_lowercase();
                    if bold
                        && name.contains("bold")
                        && !name.contains("oblique")
                        && !name.contains("italic")
                    {
                        return Some((f, false));
                    }
                    if first.is_none() {
                        first = Some(f);
                    }
                }
                regular = regular.or(first);
            } else if let Some(f) = self.load(&p, 0) {
                regular = regular.or(Some(f));
            }
            if regular.is_some() && !bold {
                break;
            }
        }
        regular.map(|f| (f, bold))
    }

    /// `W3DFontLibrary::loadFontData`: the font of a name, point size and weight, with the
    /// fallbacks (the name, Arial, Helvetica). `None` when no system font is found at all.
    pub fn get(&mut self, name: &str, point_size: i32, bold: bool) -> Option<FontId> {
        let key = (name.to_lowercase(), point_size, bold);
        if let Some(id) = self.keys.get(&key) {
            return *id;
        }
        let mut families = vec![if name.eq_ignore_ascii_case("generals") {
            "Arial".to_string()
        } else {
            name.to_string()
        }];
        for f in ["Arial", "Helvetica"] {
            if !families.iter().any(|x| x.eq_ignore_ascii_case(f)) {
                families.push(f.to_string());
            }
        }
        let mut made = None;
        for family in &families {
            if let Some((font, synthetic_bold)) = self.family_file(family, bold) {
                let px = pixel_height(point_size).max(1) as f32;
                let (ascent, descent) = font
                    .horizontal_line_metrics(px)
                    .map(|m| (m.ascent.ceil() as i32, (-m.descent).ceil() as i32))
                    .unwrap_or((px as i32, 0));
                let limit = point_size * 4 + 8;
                made = Some(Face {
                    font,
                    name: name.to_string(),
                    point_size,
                    bold,
                    synthetic_bold,
                    px,
                    ascent,
                    height: (ascent + descent).clamp(1, limit.max(1)),
                });
                break;
            }
        }
        let id = made.map(|f| {
            self.faces.push(f);
            FontId(self.faces.len() - 1)
        });
        self.keys.insert(key, id);
        id
    }

    /// `FontCharsClass::Get_Char_Height`.
    pub fn char_height(&self, font: FontId) -> i32 {
        self.faces[font.0].height
    }

    /// `FontCharsClass::Get_Char_Spacing`: the pen's advance after a character.
    pub fn char_spacing(&mut self, font: FontId, ch: char) -> i32 {
        if let Some(s) = self.spacing.get(&(font.0, ch)) {
            return *s;
        }
        let face = &self.faces[font.0];
        let m = face.font.metrics(ch, face.px);
        let advance = m.advance_width.round() as i32;
        let extent = m.width as i32 + m.xmin;
        let mut width = advance.max(extent).max(0);
        if ch == 'W' {
            width += 1;
        }
        self.spacing.insert((font.0, ch), width);
        width
    }

    /// `DisplayString::getWidth`: the width of the first `char_pos` characters (all when `None`),
    /// the sum of their spacings. Newlines add nothing; an `&` is a character like the others.
    pub fn text_width(&mut self, font: FontId, text: &str, char_pos: Option<usize>) -> i32 {
        let mut width = 0;
        for (count, ch) in text.chars().enumerate() {
            if char_pos.is_some_and(|p| count >= p) {
                break;
            }
            if ch != '\n' {
                width += self.char_spacing(font, ch);
            }
        }
        width
    }

    fn layout(&mut self, font: FontId, text: &str, fmt: TextFormat) -> Layout {
        let chars: Vec<char> = text.chars().collect();
        let h = self.char_height(font);
        let wrap = fmt.word_wrap;
        let at = |i: usize| chars.get(i).copied().unwrap_or('\0');
        let mut glyphs: Vec<Placed> = Vec::new();
        let mut hotkey = None;
        // `Cursor`, `TextureOffset.I - TextureStartX` (`off`) and `maxX` of
        // `Build_Sentence_Not_Centered`.
        let (mut cx, mut cy, mut off, mut max_x) = (0, 0, 0, 0);
        let mut calc_hot_x = false;
        let mut i = 0;
        loop {
            let mut ch = at(i);
            i += 1;
            let mut dont_blit = false;
            if fmt.hotkey && ch == '&' && at(i) != '\0' && at(i) > ' ' && at(i) != '\n' {
                let hx = if calc_hot_x { 0 } else { cx + off };
                hotkey = Some((hx, cy, at(i)));
                ch = at(i);
                i += 1;
                dont_blit = true;
            }
            let spacing = self.char_spacing(font, ch);
            let is_break = ch == ' ' || ch == '\n' || ch == '\0';
            let too_wide = fmt.hard_wrap && wrap != 0 && cx + off + spacing >= wrap;
            if is_break || too_wide {
                cx += off;
                off = 0;
                max_x = max_x.max(cx);
                if ch == ' ' {
                    if wrap > 0 {
                        let mut word_w = spacing;
                        let mut j = i;
                        while j < chars.len() && chars[j] > ' ' {
                            // `*word+1 != 0` etc. of the reference are always true.
                            if fmt.hotkey && chars[j] == '&' {
                                j += 1;
                            }
                            if let Some(&c) = chars.get(j) {
                                word_w += self.char_spacing(font, c);
                            }
                            j += 1;
                        }
                        if cx + word_w >= wrap {
                            cx = 0;
                            cy += h;
                            calc_hot_x = true;
                        }
                    }
                } else if ch == '\n' {
                    cx = 0;
                    cy += h;
                } else if ch == '\0' {
                    break;
                } else if too_wide {
                    cx = 0;
                    cy += h;
                }
            }
            if ch != '\n' {
                glyphs.push(Placed {
                    ch,
                    x: cx + off,
                    y: cy,
                    blit: !dont_blit,
                });
                off += spacing;
            }
        }
        let mut width = max_x;
        let height = cy + h;
        if fmt.centered && (wrap > 0 || chars.contains(&'\n')) {
            self.center_lines(font, &mut glyphs, width);
            if let Some((hx, hy, _)) = &mut hotkey {
                // The hot key sits at its glyph's new place.
                if let Some(g) = glyphs.iter().find(|g| !g.blit) {
                    *hx = g.x;
                    *hy = g.y;
                }
            }
        }
        width = width.max(0);
        Layout {
            glyphs,
            hotkey,
            width,
            height,
        }
    }

    /// `Build_Sentence_Centered`, approximated: every line is centred in the widest line's width.
    fn center_lines(&mut self, font: FontId, glyphs: &mut [Placed], extent: i32) {
        let mut start = 0;
        while start < glyphs.len() {
            let y = glyphs[start].y;
            let end = glyphs[start..]
                .iter()
                .position(|g| g.y != y)
                .map_or(glyphs.len(), |n| start + n);
            // The line without the spaces at its ends.
            let mut lo = start;
            while lo < end && glyphs[lo].ch == ' ' {
                lo += 1;
            }
            let mut hi = end;
            while hi > lo && glyphs[hi - 1].ch == ' ' {
                hi -= 1;
            }
            if lo < hi {
                let last = glyphs[hi - 1].x + self.char_spacing(font, glyphs[hi - 1].ch);
                let line = last - glyphs[lo].x;
                let shift = ((extent - line) / 2).max(0) - glyphs[lo].x;
                for g in &mut glyphs[start..end] {
                    g.x += shift;
                }
            }
            start = end;
        }
    }

    /// `DisplayString::getSize`: the width and height of a string laid out with `fmt`; 0, 0 for an
    /// empty string.
    pub fn measure(&mut self, font: FontId, text: &str, fmt: TextFormat) -> (i32, i32) {
        if text.is_empty() {
            return (0, 0);
        }
        let l = self.layout(font, text, fmt);
        (l.width, l.height)
    }

    /// The glyph of a character, rasterised into the atlas the first time.
    fn glyph(&mut self, font: FontId, ch: char) -> Option<Glyph> {
        if let Some(g) = self.glyphs.get(&(font.0, ch)) {
            return *g;
        }
        let face = &self.faces[font.0];
        let (m, mut cover) = face.font.rasterize(ch, face.px);
        let (mut w, h) = (m.width, m.height);
        if face.synthetic_bold && w > 0 {
            // One pixel of smear to the right.
            let mut wide = vec![0u8; (w + 1) * h];
            for y in 0..h {
                for x in 0..w {
                    let c = cover[y * w + x];
                    let a = &mut wide[y * (w + 1) + x];
                    *a = (*a).max(c);
                    let b = &mut wide[y * (w + 1) + x + 1];
                    *b = (*b).max(c);
                }
            }
            cover = wide;
            w += 1;
        }
        let top = face.ascent - (m.ymin + m.height as i32);
        let glyph = if w == 0 || h == 0 {
            None
        } else {
            let (gw, gh) = (w as u32, h as u32);
            // Shelf packing with a pixel of padding all round.
            if self.pen.0 + gw + 1 > ATLAS_SIZE {
                self.pen = (1, self.pen.1 + self.pen.2 + 1, 0);
            }
            if self.pen.1 + gh + 1 > ATLAS_SIZE {
                // Full: start over. Quads already made keep their uv, so this is for a very long
                // session only; the version change makes the renderer upload the new atlas.
                self.atlas.rgba.iter_mut().for_each(|b| *b = 0);
                self.glyphs.clear();
                self.pen = (1, 1, 0);
            }
            let (px, py) = (self.pen.0, self.pen.1);
            for y in 0..gh {
                for x in 0..gw {
                    let i = (((py + y) * ATLAS_SIZE + px + x) * 4) as usize;
                    self.atlas.rgba[i..i + 4].copy_from_slice(&[
                        255,
                        255,
                        255,
                        cover[(y * gw + x) as usize],
                    ]);
                }
            }
            self.pen = (px + gw + 1, py, self.pen.2.max(gh));
            self.version += 1;
            Some(Glyph {
                x: px,
                y: py,
                w: gw,
                h: gh,
                left: m.xmin.max(0),
                top: top.max(0),
            })
        };
        self.glyphs.insert((font.0, ch), glyph);
        glyph
    }

    /// The atlas image and a number that changes whenever it does.
    pub fn atlas(&self) -> (&Image, u32) {
        (&self.atlas, self.version)
    }

    fn emit(
        &mut self,
        font: FontId,
        ch: char,
        origin: (i32, i32),
        color: [f32; 4],
        clip: Option<[i32; 4]>,
        out: &mut Vec<OverlayQuad>,
    ) {
        let Some(g) = self.glyph(font, ch) else {
            return;
        };
        let mut r = [
            (origin.0 + g.left) as f32,
            (origin.1 + g.top) as f32,
            (origin.0 + g.left + g.w as i32) as f32,
            (origin.1 + g.top + g.h as i32) as f32,
        ];
        let s = ATLAS_SIZE as f32;
        let mut uv = [
            g.x as f32 / s,
            g.y as f32 / s,
            (g.x + g.w) as f32 / s,
            (g.y + g.h) as f32 / s,
        ];
        if let Some([cl, ct, cr, cb]) = clip {
            let (cl, ct, cr, cb) = (cl as f32, ct as f32, cr as f32, cb as f32);
            if r[2] <= cl || r[0] >= cr || r[3] <= ct || r[1] >= cb {
                return;
            }
            let (du, dv) = (
                (uv[2] - uv[0]) / (r[2] - r[0]),
                (uv[3] - uv[1]) / (r[3] - r[1]),
            );
            if r[0] < cl {
                uv[0] += (cl - r[0]) * du;
                r[0] = cl;
            }
            if r[2] > cr {
                uv[2] -= (r[2] - cr) * du;
                r[2] = cr;
            }
            if r[1] < ct {
                uv[1] += (ct - r[1]) * dv;
                r[1] = ct;
            }
            if r[3] > cb {
                uv[3] -= (r[3] - cb) * dv;
                r[3] = cb;
            }
        }
        out.push(OverlayQuad {
            rect: r,
            uv,
            color,
            texture: Some(TEXT_ATLAS_ID),
            rotated: false,
        });
    }

    /// `DisplayString::draw`: the shadow first, then the text, then the hot key character in the
    /// bold font. The quads go on the end of `out`; the overlay needs the atlas of
    /// [`atlas`](Self::atlas) under [`TEXT_ATLAS_ID`].
    pub fn draw(
        &mut self,
        font: FontId,
        text: &str,
        fmt: TextFormat,
        style: &TextStyle,
        out: &mut Vec<OverlayQuad>,
    ) {
        if text.is_empty() {
            return;
        }
        let layout = self.layout(font, text, fmt);
        if let Some(drop) = style.drop_color.filter(|c| c[3] > 0.0) {
            let o = (style.x + style.drop_offset.0, style.y + style.drop_offset.1);
            for g in layout.glyphs.iter().filter(|g| g.blit && g.ch != ' ') {
                self.emit(font, g.ch, (o.0 + g.x, o.1 + g.y), drop, style.clip, out);
            }
        }
        for g in layout.glyphs.iter().filter(|g| g.blit && g.ch != ' ') {
            self.emit(
                font,
                g.ch,
                (style.x + g.x, style.y + g.y),
                style.color,
                style.clip,
                out,
            );
        }
        if let Some((hx, hy, ch)) = layout.hotkey.filter(|_| fmt.hotkey) {
            let (name, size) = {
                let f = &self.faces[font.0];
                (f.name.clone(), f.point_size)
            };
            let bold = self.get(&name, size, true).unwrap_or(font);
            self.emit(
                bold,
                ch,
                (style.x + hx, style.y + hy),
                style.hotkey_color,
                style.clip,
                out,
            );
        }
    }

    /// Whether the face is a bold one (a test hook).
    pub fn is_bold(&self, font: FontId) -> bool {
        self.faces[font.0].bold
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib() -> Option<FontLibrary> {
        let mut l = FontLibrary::new();
        l.get("Arial", 12, false).map(|_| l)
    }

    #[test]
    fn the_windows_font_folders_are_the_systems_and_the_users() {
        let env = |name: &str| match name {
            "WINDIR" => Some("W".to_owned()),
            "LOCALAPPDATA" => Some("L".to_owned()),
            _ => None,
        };
        assert_eq!(
            windows_font_dirs(&env),
            [
                Path::new("W").join("Fonts"),
                Path::new("L").join("Microsoft").join("Windows").join("Fonts"),
            ]
        );
    }

    /// Windows calls Arial's bold file `arialbd.ttf`: it is found, not faked from the regular one.
    #[test]
    fn the_short_windows_file_names_are_found() {
        let Some(mut system) = lib() else { return };
        let source = |l: &mut FontLibrary, bold| {
            let file = ["arial.ttf", "arial bold.ttf", "arialbd.ttf"]
                .into_iter()
                .filter(|f| f.contains('b') == bold)
                .find_map(|f| l.find_file(f).cloned())?;
            std::fs::read(file).ok()
        };
        let (Some(regular), Some(bold)) = (source(&mut system, false), source(&mut system, true))
        else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("zh_fonts_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ARIAL.TTF"), regular).unwrap();
        std::fs::write(dir.join("ARIALBD.TTF"), bold).unwrap();
        let mut l = FontLibrary::with_dirs(vec![dir.clone()]);
        let id = l.get("Generals", 12, true);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!l.faces[id.expect("Arial Bold").0].synthetic_bold);
    }

    #[test]
    fn points_become_pixels_at_96_over_72() {
        assert_eq!(pixel_height(12), 16);
        assert_eq!(pixel_height(14), 19);
        assert_eq!(pixel_height(9), 12);
        assert_eq!(pixel_height(10), 13);
    }

    #[test]
    fn a_missing_family_falls_back_to_arial() {
        let Some(mut l) = lib() else { return };
        let a = l.get("Arial", 12, false).unwrap();
        let b = l.get("No Such Font Anywhere", 12, false).unwrap();
        assert_eq!(l.char_height(a), l.char_height(b));
        assert_eq!(
            l.text_width(a, "Hello", None),
            l.text_width(b, "Hello", None)
        );
        let g = l.get("Generals", 12, false).unwrap();
        assert_eq!(
            l.text_width(a, "Hello", None),
            l.text_width(g, "Hello", None)
        );
    }

    #[test]
    fn width_is_the_sum_of_spacings_and_stable() {
        let Some(mut l) = lib() else { return };
        let f = l.get("Arial", 12, false).unwrap();
        let sum: i32 = "Hello".chars().map(|c| l.char_spacing(f, c)).sum();
        assert_eq!(l.text_width(f, "Hello", None), sum);
        assert_eq!(
            l.measure(f, "Hello", TextFormat::default()),
            (sum, l.char_height(f))
        );
        assert_eq!(
            l.text_width(f, "Hello", Some(2)),
            l.text_width(f, "He", None)
        );
        assert_eq!(l.text_width(f, "a\nb", None), l.text_width(f, "ab", None));
        assert_eq!(l.measure(f, "", TextFormat::default()), (0, 0));
        // W is one wider than its extent.
        assert!(l.char_spacing(f, 'W') >= l.char_spacing(f, 'w'));
    }

    #[test]
    fn a_word_that_does_not_fit_wraps_to_the_next_line() {
        let Some(mut l) = lib() else { return };
        let f = l.get("Arial", 12, false).unwrap();
        let h = l.char_height(f);
        let one = l.measure(f, "alpha beta", TextFormat::default());
        assert_eq!(one.1, h);
        let wrap = TextFormat {
            word_wrap: l.text_width(f, "alpha", None) + 4,
            ..Default::default()
        };
        let (w, wh) = l.measure(f, "alpha beta", wrap);
        assert_eq!(wh, 2 * h, "two lines");
        assert!(w < one.0);
        // A wide wrap keeps one line.
        let wide = TextFormat {
            word_wrap: 500,
            ..Default::default()
        };
        assert_eq!(l.measure(f, "alpha beta", wide).1, h);
        // A newline always breaks.
        assert_eq!(l.measure(f, "alpha\nbeta", TextFormat::default()).1, 2 * h);
    }

    #[test]
    fn the_hotkey_marker_is_not_a_glyph_and_is_placed_before_its_letter() {
        let Some(mut l) = lib() else { return };
        let f = l.get("Arial", 12, false).unwrap();
        let fmt = TextFormat {
            hotkey: true,
            ..Default::default()
        };
        let plain = l.measure(f, "File", TextFormat::default());
        let hot = l.measure(f, "&File", fmt);
        // The marker costs no width; without the hot key flag it is a character.
        assert_eq!(hot, plain);
        assert!(l.measure(f, "&File", TextFormat::default()).0 > plain.0);
        let lay = l.layout(f, "Fi&le", fmt);
        let (hx, hy, ch) = lay.hotkey.unwrap();
        assert_eq!((hx, hy, ch), (l.text_width(f, "Fi", None), 0, 'l'));
        assert!(lay.glyphs.iter().any(|g| !g.blit));
        // A marker before a space is a plain `&`.
        assert!(l.layout(f, "a& b", fmt).hotkey.is_none());
    }

    #[test]
    fn drawing_makes_shadow_text_and_clips() {
        let Some(mut l) = lib() else { return };
        let f = l.get("Arial", 12, false).unwrap();
        let mut out = Vec::new();
        let style = TextStyle::new(10, 20, [1.0; 4], Some([0.0, 0.0, 0.0, 1.0]));
        l.draw(f, "Hi", TextFormat::default(), &style, &mut out);
        assert_eq!(out.len(), 4, "a shadow and a text quad for each letter");
        assert!(out[..2].iter().all(|q| q.color[0] == 0.0), "shadow first");
        assert!(out.iter().all(|q| q.texture == Some(TEXT_ATLAS_ID)));
        let mut clipped = Vec::new();
        let style = TextStyle {
            clip: Some([10, 20, 14, 40]),
            ..style
        };
        l.draw(f, "Hi", TextFormat::default(), &style, &mut clipped);
        assert!(clipped.len() < out.len());
        assert!(clipped
            .iter()
            .all(|q| q.rect[2] <= 14.0 && q.rect[0] >= 10.0));
        // No shadow colour, no shadow.
        let mut plain = Vec::new();
        l.draw(
            f,
            "Hi",
            TextFormat::default(),
            &TextStyle::new(0, 0, [1.0; 4], None),
            &mut plain,
        );
        assert_eq!(plain.len(), 2);
    }

    #[test]
    fn glyph_coverage_is_deterministic() {
        let Some(mut a) = lib() else { return };
        let Some(mut b) = lib() else { return };
        let (fa, fb) = (
            a.get("Arial", 14, true).unwrap(),
            b.get("Arial", 14, true).unwrap(),
        );
        let mut out = Vec::new();
        for ch in "Zero Hour 0123".chars() {
            a.emit(fa, ch, (0, 0), [1.0; 4], None, &mut out);
            b.emit(fb, ch, (0, 0), [1.0; 4], None, &mut out);
        }
        assert_eq!(a.atlas().0.rgba, b.atlas().0.rgba);
        assert!(a.atlas().0.rgba.iter().any(|&v| v != 0));
        assert!(a.is_bold(fa));
    }

    #[test]
    fn centred_lines_are_centred_in_the_widest() {
        let Some(mut l) = lib() else { return };
        let f = l.get("Arial", 12, false).unwrap();
        let fmt = TextFormat {
            centered: true,
            ..Default::default()
        };
        let lay = l.layout(f, "wwwwwwwwww\nww", fmt);
        let second: Vec<_> = lay.glyphs.iter().filter(|g| g.y > 0).collect();
        let w2 = l.text_width(f, "ww", None);
        assert_eq!(second[0].x, (lay.width - w2) / 2);
    }
}
