//! The control bar's windows on screen: `Window\ControlBar.wnd` made into a window tree by
//! `zh_client_core::window_script` (the reference's `winCreateFromScript`), and each window drawn
//! as quads over the 3D frame: its image from the parsed `MappedImage` set (the texture file
//! through the same TGA and DDS loaders the models use) or its fill colour.
//!
//! The drawing follows the shape of the reference's window draw functions
//! (`vendor/GeneralsX/Core/GameEngineDevice/Source/W3DDevice/GameClient/GUI/Gadget/W3DPushButton.cpp`,
//! `W3DGadgetPushButtonImageDrawOne`): a button picks its image by state (disabled, highlighted,
//! selected), a window whose draw function is `W3DNoDraw` draws nothing itself, children are
//! drawn over their parent. The other gadgets (text, lists, sliders, the radar) draw their image
//! or colour only.
//!
//! Not done: text (no font renderer yet), the radar and the build queue's progress, the video
//! buffers, and tooltips. The windows that the reference's `ControlBar::init` shows or hides and
//! the buttons `populateCommand` fills (the control bar's context, `zh_client_core::control_bar`)
//! are not wired to this tree, so the bar shows its frame and its default state.
//! A window that takes input (`get_window_under_cursor`) swallows the mouse, so a click on the bar
//! does not order the units behind it.

use std::collections::BTreeMap;

use zh_assets::client_ini::image::ImageCollection;
use zh_assets::wnd;
use zh_client_core::window::{
    DrawData, GameWindow, WinId, WindowManager, GWS_PUSH_BUTTON, WIN_STATE_HILITED,
    WIN_STATE_SELECTED, WIN_STATUS_ENABLED, WIN_STATUS_HIDDEN,
};
use zh_client_core::window_script::{create_layout, FunctionLexicon};
use zh_common::core::name_key_generator::NameKeyGenerator;
use zh_render::texture::{dds_image, tga_image};
use zh_render::{Image, OverlayQuad, OverlayTexture};

use crate::render::FileReader;

/// Where the layout lives in the game's archives.
pub const CONTROL_BAR_WND: &str = "Window\\ControlBar.wnd";

/// The control bar's window tree for a display size, and the images it has loaded.
pub struct ControlBarUi {
    mgr: WindowManager,
    images: ImageCollection,
    read: FileReader,
    /// The texture files read so far (`None`: not found), with the overlay id each one has.
    textures: BTreeMap<String, (u64, Option<Image>)>,
    file: wnd::WndFile,
    lexicon: FunctionLexicon,
    names: NameKeyGenerator,
    size: (i32, i32),
}

/// The image a window of a state draws, from its three draw sets
/// (`W3DGadgetPushButtonImageDrawOne`: enabled and disabled 0, selected 1, hilited 0, 1).
fn pick_draw(w: &GameWindow) -> &DrawData {
    let selected = w.state & WIN_STATE_SELECTED != 0;
    let hilited = w.state & WIN_STATE_HILITED != 0;
    let i = usize::from(selected);
    if !w.has_status(WIN_STATUS_ENABLED) {
        &w.disabled_draw[i]
    } else if hilited {
        &w.hilite_draw[i]
    } else if selected {
        // An enabled, selected button shows its hilited selected image.
        &w.hilite_draw[1]
    } else {
        &w.enabled_draw[0]
    }
}

/// Whether a window's draw function is one of the control bar's own (the radar, the power bar,
/// the command grid, the background and foreground markers, `W3DNoDraw`), which this slice does
/// not port: such a window draws nothing itself. The default and the gadget draw functions
/// (`W3DGameWinDefaultDraw`, `W3DGadget*`) and the windows with none are drawn.
fn custom_draw(name: &str) -> bool {
    name.starts_with("W3D") && name != "W3DGameWinDefaultDraw" && !name.starts_with("W3DGadget")
}

fn argb(c: i32) -> [f32; 4] {
    let c = c as u32;
    let ch = |shift: u32| ((c >> shift) & 0xff) as f32 / 255.0;
    [ch(16), ch(8), ch(0), ch(24)]
}

impl ControlBarUi {
    /// Reads and creates the control bar's windows for a `width` by `height` display.
    pub fn new(
        read: FileReader,
        images: ImageCollection,
        width: i32,
        height: i32,
    ) -> Result<Self, String> {
        let bytes = read(CONTROL_BAR_WND).ok_or("no Window\\ControlBar.wnd")?;
        let file = wnd::parse(&bytes).map_err(|e| format!("ControlBar.wnd: {e}"))?;
        let lexicon = FunctionLexicon::engine_tables();
        let mut names = NameKeyGenerator::new();
        names.init();
        let mut ui = Self {
            mgr: WindowManager::new(width, height),
            images,
            read,
            textures: BTreeMap::new(),
            file,
            lexicon,
            names,
            size: (width, height),
        };
        ui.rebuild(width, height)?;
        Ok(ui)
    }

    /// Makes the window tree again for a new display size (the layout scales its rectangles from
    /// its creation resolution when it is made).
    fn rebuild(&mut self, width: i32, height: i32) -> Result<(), String> {
        let mut mgr = WindowManager::new(width, height);
        create_layout(
            &mut mgr,
            CONTROL_BAR_WND,
            &self.file,
            &self.lexicon,
            &mut self.names,
        )?;
        self.mgr = mgr;
        self.size = (width, height);
        Ok(())
    }

    /// The window manager, for the translators of the window input.
    pub fn windows(&self) -> &WindowManager {
        &self.mgr
    }

    /// The top-level windows' count (a layout loaded and made).
    pub fn window_count(&self) -> usize {
        self.mgr.top_level().len()
    }

    /// Whether a window that takes input is at the pixel (`GameWindowManager::getWindowUnderCursor`):
    /// the mouse over it is the interface's, not the world's.
    pub fn takes_mouse_at(&self, x: i32, y: i32) -> bool {
        self.mgr.get_window_under_cursor(x, y, false).is_some()
    }

    fn texture(&mut self, filename: &str) -> Option<u64> {
        if !self.textures.contains_key(filename) {
            let stem = filename.rsplit_once('.').map_or(filename, |(s, _)| s);
            let mut image = None;
            for dir in ["Art\\Textures", "Data\\English\\Art\\Textures"] {
                for (ext, dds) in [("tga", false), ("dds", true)] {
                    if let Some(bytes) = (self.read)(&format!("{dir}\\{stem}.{ext}")) {
                        image = if dds {
                            dds_image(&bytes)
                        } else {
                            tga_image(&bytes)
                        };
                        if image.is_some() {
                            break;
                        }
                    }
                }
                if image.is_some() {
                    break;
                }
            }
            let id = self.textures.len() as u64;
            self.textures.insert(filename.to_owned(), (id, image));
        }
        let (id, image) = &self.textures[filename];
        image.as_ref().map(|_| *id)
    }

    fn draw_window(&mut self, id: WinId, out: &mut Vec<OverlayQuad>) {
        let w = self.mgr.window(id).clone();
        if w.has_status(WIN_STATUS_HIDDEN) {
            return;
        }
        let (x, y) = self.mgr.win_get_screen_position(id);
        let (width, height) = w.size;
        let no_draw = w.callbacks.draw.as_deref().is_some_and(custom_draw);
        if !no_draw {
            let data = pick_draw(&w);
            let image = data
                .image
                .as_deref()
                .and_then(|name| self.images.find(name).cloned());
            let mut drew = false;
            if let Some(img) = image {
                if let Some(tex) = self.texture(&img.filename) {
                    let (ox, oy) = w.image_offset;
                    let (lo, hi) = (img.uv_coords.lo, img.uv_coords.hi);
                    out.push(OverlayQuad {
                        rect: [
                            (x + ox) as f32,
                            (y + oy) as f32,
                            (x + ox + width) as f32,
                            (y + oy + height) as f32,
                        ],
                        uv: [lo.x, lo.y, hi.x, hi.y],
                        color: [1.0; 4],
                        texture: Some(tex),
                    });
                    drew = true;
                }
            }
            // A window with no image shows its fill colour, when it has one. A push button never
            // does: its image draw function draws nothing without an image, and the images of the
            // command buttons come from the control bar's context (not wired here), so the
            // layout's placeholder colours stay unseen.
            let button = w.style & GWS_PUSH_BUTTON != 0;
            if !drew
                && !button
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
            if !button
                && data.border_color != wnd::WIN_COLOR_UNDEFINED
                && (data.border_color as u32) >> 24 != 0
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
        // `children` is front first: the back ones are drawn first.
        for &child in w.children.iter().rev() {
            self.draw_window(child, out);
        }
    }

    /// Resizes the tree for the display, and returns the quads of the bar (back to front) with
    /// the textures they name.
    pub fn quads(&mut self, width: i32, height: i32) -> Vec<OverlayQuad> {
        if (width, height) != self.size && width > 0 && height > 0 {
            let _ = self.rebuild(width, height);
        }
        let mut out = Vec::new();
        let tops: Vec<WinId> = self.mgr.top_level().to_vec();
        for id in tops.into_iter().rev() {
            self.draw_window(id, &mut out);
        }
        out
    }

    /// The textures the quads of the last [`quads`](Self::quads) used.
    pub fn overlay_textures(&self) -> Vec<OverlayTexture<'_>> {
        self.textures
            .values()
            .filter_map(|(id, image)| {
                image
                    .as_ref()
                    .map(|image| OverlayTexture { id: *id, image })
            })
            .collect()
    }
}
