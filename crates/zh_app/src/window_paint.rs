//! A window tree as quads: the shell's screens drawn the way the reference's default window
//! draw functions do (`W3DGameWinDefaultDraw`, `W3DGadgetPushButtonImageDraw` and the other
//! gadget image draws): each window shows the image of its state (disabled, hilited, selected),
//! or its fill colour when it has no image, then its border colour; children are drawn over their
//! parent, the front child last.
//!
//! The text of the windows and the gadgets' rows is not drawn here: text drawing is the font
//! renderer's. A window's label stays in `GameWindow::text_label` and `text`.
//!
//! The draw callbacks the shell's windows name (`W3DMainMenuButtonDropShadowDraw` and the like)
//! draw the same image; their extras (drop shadows, the clock) are not drawn.

use std::collections::BTreeMap;

use zh_assets::client_ini::image::ImageCollection;
use zh_assets::wnd;
use zh_client_core::window::{
    DrawData, GameWindow, WinId, WindowManager, GWS_CHECK_BOX, GWS_ENTRY_FIELD, GWS_HORZ_SLIDER,
    GWS_PROGRESS_BAR, GWS_PUSH_BUTTON, GWS_RADIO_BUTTON, GWS_STATIC_TEXT, GWS_VERT_SLIDER,
    WIN_STATE_HILITED, WIN_STATE_SELECTED, WIN_STATUS_ENABLED, WIN_STATUS_HIDDEN,
};
use zh_render::texture::{dds_image, tga_image};
use zh_render::{Image, OverlayQuad, OverlayTexture};

use crate::render::FileReader;

/// The ids of the shell's textures start here, clear of the control bar's and the radar's.
const TEXTURE_BASE: u64 = 1_000_000;

/// Draws window trees, keeping the textures it has read.
pub struct Painter {
    images: ImageCollection,
    read: FileReader,
    textures: BTreeMap<String, (u64, Option<Image>)>,
}

fn argb(c: i32) -> [f32; 4] {
    let c = c as u32;
    let ch = |shift: u32| ((c >> shift) & 0xff) as f32 / 255.0;
    [ch(16), ch(8), ch(0), ch(24)]
}

/// The draw data of a window's state.
fn pick(w: &GameWindow) -> &DrawData {
    let selected = usize::from(w.state & WIN_STATE_SELECTED != 0);
    if !w.has_status(WIN_STATUS_ENABLED) {
        let d = &w.disabled_draw[selected];
        return if d.image.is_none() && d.color == wnd::WIN_COLOR_UNDEFINED {
            &w.disabled_draw[0]
        } else {
            d
        };
    }
    if w.state & WIN_STATE_HILITED != 0 {
        let d = &w.hilite_draw[selected];
        if d.image.is_some() || d.color != wnd::WIN_COLOR_UNDEFINED {
            return d;
        }
        return &w.hilite_draw[0];
    }
    let d = &w.enabled_draw[selected];
    if d.image.is_none() && d.color == wnd::WIN_COLOR_UNDEFINED {
        &w.enabled_draw[0]
    } else {
        d
    }
}

impl Painter {
    pub fn new(read: FileReader, images: ImageCollection) -> Self {
        Self {
            images,
            read,
            textures: BTreeMap::new(),
        }
    }

    /// The mapped images the painter knows.
    pub fn images(&self) -> &ImageCollection {
        &self.images
    }

    fn texture(&mut self, filename: &str) -> Option<u64> {
        if !self.textures.contains_key(filename) {
            let stem = filename.rsplit_once('.').map_or(filename, |(s, _)| s);
            let mut image = None;
            'found: for dir in ["Art\\Textures", "Data\\English\\Art\\Textures"] {
                for (ext, dds) in [("tga", false), ("dds", true)] {
                    if let Some(bytes) = (self.read)(&format!("{dir}\\{stem}.{ext}")) {
                        image = if dds {
                            dds_image(&bytes)
                        } else {
                            tga_image(&bytes)
                        };
                        if image.is_some() {
                            break 'found;
                        }
                    }
                }
            }
            let id = TEXTURE_BASE + self.textures.len() as u64;
            self.textures.insert(filename.to_owned(), (id, image));
        }
        let (id, image) = &self.textures[filename];
        image.as_ref().map(|_| *id)
    }

    /// One mapped image as a quad over `rect` (`left, top, right, bottom`).
    pub fn image_quad(
        &mut self,
        name: &str,
        rect: [f32; 4],
        color: [f32; 4],
    ) -> Option<OverlayQuad> {
        let img = self.images.find(name).cloned()?;
        let tex = self.texture(&img.filename)?;
        let (lo, hi) = (img.uv_coords.lo, img.uv_coords.hi);
        Some(OverlayQuad {
            rect,
            uv: [lo.x, lo.y, hi.x, hi.y],
            color,
            texture: Some(tex),
        })
    }

    fn draw_window(&mut self, mgr: &WindowManager, id: WinId, out: &mut Vec<OverlayQuad>) {
        let w = mgr.window(id);
        if w.has_status(WIN_STATUS_HIDDEN) {
            return;
        }
        let (x, y) = mgr.win_get_screen_position(id);
        let (width, height) = w.size;
        if width > 0 && height > 0 && w.callbacks.draw.as_deref() != Some("W3DNoDraw") {
            let data = pick(w).clone();
            let mut drew = false;
            if let Some(name) = data.image.as_deref() {
                let (ox, oy) = w.image_offset;
                let rect = [
                    (x + ox) as f32,
                    (y + oy) as f32,
                    (x + ox + width) as f32,
                    (y + oy + height) as f32,
                ];
                if let Some(q) = self.image_quad(name, rect, [1.0; 4]) {
                    out.push(q);
                    drew = true;
                }
            }
            // The gadgets draw their images and their text; the fill colour is the layout's
            // placeholder and shows only on plain windows.
            let gadget = w.style
                & (GWS_PUSH_BUTTON
                    | GWS_STATIC_TEXT
                    | GWS_CHECK_BOX
                    | GWS_RADIO_BUTTON
                    | GWS_HORZ_SLIDER
                    | GWS_VERT_SLIDER
                    | GWS_ENTRY_FIELD
                    | GWS_PROGRESS_BAR)
                != 0;
            if !drew
                && !gadget
                && data.color != wnd::WIN_COLOR_UNDEFINED
                && (data.color as u32) >> 24 != 0
            {
                out.push(OverlayQuad::fill(
                    x as f32,
                    y as f32,
                    width as f32,
                    height as f32,
                    argb(data.color),
                ));
            }
            if data.border_color != wnd::WIN_COLOR_UNDEFINED
                && (data.border_color as u32) >> 24 != 0
                && !drew
            {
                out.extend(OverlayQuad::open(
                    x as f32,
                    y as f32,
                    width as f32,
                    height as f32,
                    1.0,
                    argb(data.border_color),
                ));
            }
        }
        let children: Vec<WinId> = w.children.iter().rev().copied().collect();
        for child in children {
            self.draw_window(mgr, child, out);
        }
    }

    /// Every top-level window of the manager, back to front.
    pub fn quads(&mut self, mgr: &WindowManager) -> Vec<OverlayQuad> {
        let mut out = Vec::new();
        for &id in mgr.top_level().iter().rev() {
            self.draw_window(mgr, id, &mut out);
        }
        out
    }

    /// The textures the quads made so far use.
    pub fn overlay_textures(&self) -> Vec<OverlayTexture<'_>> {
        self.textures
            .values()
            .filter_map(|(id, image)| {
                image
                    .as_ref()
                    .map(|image| OverlayTexture { id: *id, version: 0, image })
            })
            .collect()
    }
}
