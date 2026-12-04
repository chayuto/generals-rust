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
    GWS_PROGRESS_BAR, GWS_PUSH_BUTTON, GWS_RADIO_BUTTON, GWS_SCROLL_LISTBOX, GWS_STATIC_TEXT,
    GWS_VERT_SLIDER,
    WIN_STATE_HILITED, WIN_STATE_SELECTED, WIN_STATUS_ENABLED, WIN_STATUS_HIDDEN,
};
use zh_render::texture::tga_image;
use zh_render::{Image, OverlayQuad, OverlayTexture};

use crate::render::FileReader;

/// The ids of the shell's textures start here, clear of the control bar's and the radar's.
const TEXTURE_BASE: u64 = 1_000_000;

/// Draws window trees, keeping the textures it has read.
pub struct Painter {
    images: ImageCollection,
    read: FileReader,
    textures: BTreeMap<String, (u64, Option<Image>)>,
    /// The windows that draw a map's picture, set by the shell before it draws.
    pub previews: BTreeMap<WinId, crate::map_preview::PreviewView>,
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
            previews: BTreeMap::new(),
        }
    }

    /// The mapped images the painter knows.
    pub fn images(&self) -> &ImageCollection {
        &self.images
    }

    fn texture(&mut self, filename: &str) -> Option<u64> {
        if !self.textures.contains_key(filename) {
            let image = crate::render::texture_image(&*self.read, filename);
            let id = TEXTURE_BASE + self.textures.len() as u64;
            self.textures.insert(filename.to_owned(), (id, image));
        }
        let (id, image) = &self.textures[filename];
        image.as_ref().map(|_| *id)
    }

    /// The picture of a map, `Maps\<map>\<map>.tga`.
    fn preview_texture(&mut self, map: &str) -> Option<u64> {
        let key = format!("map:{}", map.to_ascii_lowercase());
        if !self.textures.contains_key(&key) {
            let image = (self.read)(&format!("Maps\\{map}\\{map}.tga")).and_then(|b| tga_image(&b));
            let id = TEXTURE_BASE + self.textures.len() as u64;
            self.textures.insert(key.clone(), (id, image));
        }
        let (id, image) = &self.textures[&key];
        image.as_ref().map(|_| *id)
    }

    /// `W3DDrawMapPreview`: black bars where the picture does not fill the window, the picture
    /// (a grey fill without one) at the map's aspect, and a line along each bar's inner edge.
    fn draw_map_preview(
        &mut self,
        view: &crate::map_preview::PreviewView,
        (x, y): (i32, i32),
        (width, height): (i32, i32),
        out: &mut Vec<OverlayQuad>,
    ) {
        let f = |v: i32| v as f32;
        if view.no_map {
            // `W3DGameWinDefaultDraw` with the `UnknownMap` image, and the frame.
            out.extend(self.image_quad(
                "UnknownMap",
                [f(x), f(y), f(x + width), f(y + height)],
                [1.0; 4],
            ));
            self.push_skinny_border(x, y, width, height, out);
            return;
        }
        let (ul, lr) = crate::map_preview::find_draw_positions((x, y), (width, height), view.extent);
        let black = [0.0, 0.0, 0.0, 1.0];
        let line = [50.0 / 255.0, 50.0 / 255.0, 50.0 / 255.0, 1.0];
        if view.extent.0 / width as f32 >= view.extent.1 / height as f32 {
            out.push(OverlayQuad::fill(f(x), f(y), f(width), f(ul.1 - y - 1), black));
            out.push(OverlayQuad::fill(f(x), f(lr.1 + 1), f(width), f(y + height - lr.1 - 1), black));
            out.push(OverlayQuad::fill(f(x), f(ul.1), f(width), 1.0, line));
            out.push(OverlayQuad::fill(f(x), f(lr.1 + 1), f(width), 1.0, line));
        } else {
            out.push(OverlayQuad::fill(f(x), f(y), f(ul.0 - x - 1), f(height), black));
            out.push(OverlayQuad::fill(f(lr.0 + 1), f(y), f(width - (lr.0 - x) - 1), f(height), black));
            out.push(OverlayQuad::fill(f(ul.0), f(y), 1.0, f(height), line));
            out.push(OverlayQuad::fill(f(lr.0 + 1), f(y), 1.0, f(height), line));
        }
        let rect = [f(ul.0), f(ul.1), f(lr.0), f(lr.1)];
        match self.preview_texture(&view.map) {
            Some(tex) => out.push(OverlayQuad {
                rect,
                uv: [0.0, 0.0, 1.0, 1.0],
                color: [1.0; 4],
                texture: Some(tex),
                rotated: false,
            }),
            // No picture: the `UnknownMap` image, or the grey fill without that image.
            None => match self.image_quad("UnknownMap", rect, [1.0; 4]) {
                Some(q) => out.push(q),
                None => out.push(OverlayQuad::fill(
                    rect[0],
                    rect[1],
                    rect[2] - rect[0],
                    rect[3] - rect[1],
                    line,
                )),
            },
        }
        // The markers: tech buildings, then supply sources, over the picture.
        let size = crate::map_preview::SUPPLY_TECH_SIZE;
        for (image, list) in [("TecBuilding", &view.tech), ("Cash", &view.supply)] {
            for &(mx, my) in list {
                let (l, t) = (x + mx, y + my);
                out.extend(self.image_quad(image, [f(l), f(t), f(l + size), f(t + size)], [1.0; 4]));
            }
        }
        self.push_skinny_border(x, y, width, height, out);
    }

    /// `drawSkinnyBorder` around the window, one pixel outside it.
    fn push_skinny_border(&mut self, x: i32, y: i32, width: i32, height: i32, out: &mut Vec<OverlayQuad>) {
        let f = |v: i32| v as f32;
        for (name, [l, t, r, b]) in
            crate::map_preview::skinny_border(x - 1, y - 1, width + 2, height + 2)
        {
            out.extend(self.image_quad(name, [f(l), f(t), f(r), f(b)], [1.0; 4]));
        }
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
            // `IMAGE_STATUS_ROTATED_90_CLOCKWISE`.
            rotated: img.status & 1 != 0,
        })
    }

    fn draw_window(
        &mut self,
        mgr: &WindowManager,
        id: WinId,
        out: &mut Vec<OverlayQuad>,
        mut text: Option<&mut crate::text_ui::TextUi>,
    ) {
        let w = mgr.window(id);
        if w.has_status(WIN_STATUS_HIDDEN) {
            return;
        }
        let (x, y) = mgr.win_get_screen_position(id);
        let (width, height) = w.size;
        let preview = self.previews.get(&id).filter(|v| v.window == w.name).cloned();
        if let Some(view) = &preview {
            self.draw_map_preview(view, (x, y), (width, height), out);
        }
        if preview.is_none()
            && width > 0
            && height > 0
            && w.callbacks.draw.as_deref() != Some("W3DNoDraw")
        {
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
        if w.style & GWS_SCROLL_LISTBOX != 0 {
            self.draw_list_selection(mgr, id, out);
        }
        // The window's own text goes over its images and under its children's.
        if let Some(ui) = text.as_deref_mut() {
            crate::text_ui::draw_window_text(mgr, id, ui, out);
        }
        let children: Vec<WinId> = w.children.iter().rev().copied().collect();
        for child in children {
            self.draw_window(mgr, child, out, text.as_deref_mut());
        }
    }

    /// The selection bar of a list box (`drawListBoxText`'s `selected` rows, `drawHiliteBar`):
    /// the selected item images of the window's state (draw data 1 to 4: left end, right end,
    /// centre and small centre), or the selected item colour and border when it has no images
    /// (`W3DGadgetListBoxDraw`). The centre piece is stretched between the ends.
    fn draw_list_selection(&mut self, mgr: &WindowManager, id: WinId, out: &mut Vec<OverlayQuad>) {
        let w = mgr.window(id);
        let Some(list) = mgr.list_data(id) else {
            return;
        };
        let (x, y) = mgr.win_get_screen_position(id);
        let (mut width, height) = w.size;
        if let Some(s) = list.slider {
            if !mgr.window(s).has_status(WIN_STATUS_HIDDEN) {
                width -= mgr.window(s).size.0;
            }
        }
        // The state picks the set (`W3DListBox.cpp`: disabled, hilited, else enabled).
        let set = if !w.has_status(WIN_STATUS_ENABLED) {
            &w.disabled_draw
        } else if w.state & WIN_STATE_HILITED != 0 {
            &w.hilite_draw
        } else {
            &w.enabled_draw
        };
        let (clip_lo, clip_hi) = (y - 3, y + height - 1);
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
            let selected = if list.multi_select {
                list.selections.iter().take_while(|&&s| s >= 0).any(|&s| s == i as i32)
            } else {
                list.select_pos == i as i32
            };
            if selected {
                let start_y = draw_y.max(clip_lo);
                let end_y = (draw_y + line).min(clip_hi);
                let images: Vec<Option<&str>> =
                    (1..=4).map(|k| set[k].image.as_deref()).collect();
                if images.iter().all(Option::is_some) && end_y > start_y {
                    // Left end, the centre between, the right end.
                    let size = |p: &Self, n: &str| p.images.find(n).map_or(0, |i| i.image_size.x);
                    let (lw, rw) = (size(self, images[0].unwrap()), size(self, images[1].unwrap()));
                    let (x0, x1) = ((x + 1) as f32, (x + width) as f32);
                    let (top, bottom) = (start_y as f32, end_y as f32);
                    let (lw, rw) = (lw as f32, rw as f32);
                    let parts = [
                        (images[2].unwrap(), [x0 + lw, top, x1 - rw, bottom]),
                        (images[0].unwrap(), [x0, top, x0 + lw, bottom]),
                        (images[1].unwrap(), [x1 - rw, top, x1, bottom]),
                    ];
                    for (name, rect) in parts {
                        if let Some(q) = self.image_quad(name, rect, [1.0; 4]) {
                            out.push(q);
                        }
                    }
                } else if end_y > start_y {
                    let d = &set[1];
                    if d.border_color != wnd::WIN_COLOR_UNDEFINED {
                        out.extend(OverlayQuad::open(
                            x as f32,
                            start_y as f32,
                            width as f32,
                            (end_y - start_y) as f32,
                            1.0,
                            argb(d.border_color),
                        ));
                    }
                    if d.color != wnd::WIN_COLOR_UNDEFINED && (d.color as u32) >> 24 != 0 {
                        out.push(OverlayQuad::fill(
                            (x + 1) as f32,
                            (start_y + 1) as f32,
                            (width - 2) as f32,
                            (end_y - start_y - 2).max(0) as f32,
                            argb(d.color),
                        ));
                    }
                }
            }
            draw_y += line;
        }
    }

    /// Every top-level window of the manager, back to front.
    pub fn quads(&mut self, mgr: &WindowManager) -> Vec<OverlayQuad> {
        self.quads_with_text(mgr, None)
    }

    /// [`quads`](Self::quads) with each window's text drawn over its images.
    pub fn quads_with_text(
        &mut self,
        mgr: &WindowManager,
        mut text: Option<&mut crate::text_ui::TextUi>,
    ) -> Vec<OverlayQuad> {
        let mut out = Vec::new();
        for &id in mgr.top_level().iter().rev() {
            self.draw_window(mgr, id, &mut out, text.as_deref_mut());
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
