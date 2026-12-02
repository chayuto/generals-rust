//! The base texture atlas of the terrain: the tile classes laid out where `AtlasLayout` (the
//! reference's `updateTileTexturePositions`) put them, at a quarter of the reference resolution.
//!
//! The reference lays 256 pixel tiles in an 8192 pixel wide texture. Texture coordinates are
//! fractions of that texture, so an atlas drawn at one quarter size (64 pixel tiles, 2048 wide)
//! is sampled with the same coordinates. This is also the size of the legacy retail tile grids.

use zh_client_core::terrain_mesh::{AtlasLayout, TEXTURE_WIDTH, TILE_OFFSET, TILE_PIXEL_EXTENT};

/// A reduction of the reference atlas: reference pixels divided by this are atlas pixels.
pub const ATLAS_SCALE: i32 = 4;

/// An 8-bit RGBA image, top row first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Image {
    fn px(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        [
            self.rgba[i],
            self.rgba[i + 1],
            self.rgba[i + 2],
            self.rgba[i + 3],
        ]
    }
}

/// A flat stand-in colour for a class without an image.
pub fn class_color(index: usize) -> [u8; 4] {
    const PALETTE: [[u8; 4]; 6] = [
        [88, 128, 60, 255],
        [128, 120, 108, 255],
        [196, 176, 120, 255],
        [70, 96, 120, 255],
        [140, 90, 70, 255],
        [100, 110, 70, 255],
    ];
    PALETTE[index % PALETTE.len()]
}

/// A procedural class image for tests and for maps whose textures are not at hand: the class
/// colour with a checker and a diagonal so the tile edges and orientation show.
pub fn procedural_class_image(index: usize, side: u32) -> Image {
    let base = class_color(index);
    let mut rgba = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
            let checker = ((x * 8 / side) + (y * 8 / side)) % 2 == 0;
            let diag = x.abs_diff(y) < side / 32 + 1;
            let k: i32 = if diag {
                -50
            } else if checker {
                14
            } else {
                -14
            };
            for c in 0..3 {
                rgba.push((i32::from(base[c]) + k).clamp(0, 255) as u8);
            }
            rgba.push(255);
        }
    }
    Image {
        width: side,
        height: side,
        rgba,
    }
}

/// Builds the atlas. `classes[k]` is the image of texture class `k` (any square size, scaled by
/// nearest neighbour) or `None` for a flat colour.
pub fn build_atlas(layout: &AtlasLayout, class_widths: &[i32], classes: &[Option<Image>]) -> Image {
    let width = (TEXTURE_WIDTH / ATLAS_SCALE) as u32;
    let height = (layout.tex_height / ATLAS_SCALE).max(1) as u32;
    let mut out = Image {
        width,
        height,
        rgba: vec![0; (width * height * 4) as usize],
    };
    let border = (TILE_OFFSET / 2 / ATLAS_SCALE).max(1) as u32;
    for (k, &(px, py)) in layout.class_pos.iter().enumerate() {
        if px <= 0 {
            continue; // not placed
        }
        let side = (class_widths[k] * TILE_PIXEL_EXTENT / ATLAS_SCALE) as u32;
        let (x0, y0) = ((px / ATLAS_SCALE) as u32, (py / ATLAS_SCALE) as u32);
        if x0 + side > width || y0 + side > height {
            continue;
        }
        let flat = class_color(k);
        for y in 0..side {
            for x in 0..side {
                let c = match classes.get(k).and_then(|i| i.as_ref()) {
                    Some(img) if img.width > 0 && img.height > 0 => {
                        img.px(x * img.width / side, y * img.height / side)
                    }
                    _ => flat,
                };
                let i = (((y0 + y) * width + x0 + x) * 4) as usize;
                out.rgba[i..i + 4].copy_from_slice(&c);
            }
        }
        // The reference repeats the class's opposite edge in the border so bilinear filtering
        // across a class edge does not pick up a neighbour's colours.
        for b in 1..=border {
            for y in 0..side {
                let row = ((y0 + y) * width) as usize;
                let (l, r) = ((x0 - b) as usize, (x0 + side + b - 1) as usize);
                let (src_l, src_r) = ((x0 + side - b) as usize, (x0 + b - 1) as usize);
                out.rgba
                    .copy_within((row + src_l) * 4..(row + src_l) * 4 + 4, (row + l) * 4);
                out.rgba
                    .copy_within((row + src_r) * 4..(row + src_r) * 4 + 4, (row + r) * 4);
            }
            for x in (x0 - border)..(x0 + side + border) {
                let (top, bottom) = ((y0 - b) as usize, (y0 + side + b - 1) as usize);
                let (src_t, src_b) = ((y0 + side - b) as usize, (y0 + b - 1) as usize);
                let w = width as usize;
                out.rgba.copy_within(
                    (src_t * w + x as usize) * 4..(src_t * w + x as usize) * 4 + 4,
                    (top * w + x as usize) * 4,
                );
                out.rgba.copy_within(
                    (src_b * w + x as usize) * 4..(src_b * w + x as usize) * 4 + 4,
                    (bottom * w + x as usize) * 4,
                );
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use zh_client_core::terrain_mesh::synthetic_map;

    #[test]
    fn atlas_places_class_images_where_the_layout_says() {
        let map = synthetic_map(16, 16);
        let bt = map.blend_tile_data.as_ref().unwrap();
        let layout = AtlasLayout::compute(bt, AtlasLayout::tiles_of_classes(bt));
        let widths: Vec<i32> = bt.texture_classes.iter().map(|c| c.width).collect();
        let images: Vec<Option<Image>> = (0..3)
            .map(|k| Some(procedural_class_image(k, 128)))
            .collect();
        let atlas = build_atlas(&layout, &widths, &images);
        assert_eq!((atlas.width, atlas.height), (2048, 256));
        // Class 0 starts at reference pixel (4, 4), atlas pixel (1, 1).
        let i = ((1 * 2048 + 1) * 4) as usize;
        assert_eq!(atlas.rgba[i + 3], 255);
        // Outside any class stays transparent black.
        assert_eq!(atlas.rgba[((200 * 2048 + 1500) * 4 + 3) as usize], 0);
    }
}
