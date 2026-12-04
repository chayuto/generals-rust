//! The house (player) colour of a model, as `W3DAssetManager` applies it
//! (`W3DAssetManager.cpp`: `Recolor_Mesh`, `Recolor_Texture_One_Time`, `Remap_Palette`,
//! `Recolor_Vertex_Material`; `WW3D2/colorspace.h` for the HSV conversions).
//!
//! `Create_Render_Obj(name, scale, color)` recolours a render object when the colour's
//! low 24 bits are not zero (black means no colouring):
//! - a mesh whose name after the `.` starts with `HOUSECOLOR`: its vertex materials take
//!   the colour as ambient and diffuse;
//! - a texture whose name starts with `ZHC`: the fourth letter `D` makes a palette
//!   texture (the sixteen top-row pixels become a ramp of the colour); `A` takes the hue
//!   of the colour and the saturation scaled by it for every pixel whose alpha is below
//!   opaque, and makes the texture opaque. Any other fourth letter stays as it is.
//!
//! Only the 32-bit surface paths are ported; the reference remaps ARGB4444 surfaces in
//! 16 bits, which differs by the quantisation of the format.
//!
//! Tests: the unit tests below.

use crate::mesh_prep::Material;

/// `TEAM_COLOR_PALETTE_SIZE`.
pub const TEAM_COLOR_PALETTE_SIZE: usize = 16;
/// `houseColorScale`.
pub const HOUSE_COLOR_SCALE: [u32; TEAM_COLOR_PALETTE_SIZE] = [
    255, 239, 223, 211, 195, 174, 167, 151, 135, 123, 107, 91, 79, 63, 47, 35,
];

/// `Object::getIndicatorColor`: the colour a script gave the object (`NAMED_CUSTOM_COLOR`, kept by
/// the logic as `Object::indicator_color`, 0 for none) or else its controlling player's colour.
/// The model's house colour, the radar dot and the selection flash use it, not the player's
/// colour directly. `player_color` is what the caller has for the controlling player (0 for none).
pub fn indicator_color(custom: i32, player_color: i32) -> i32 {
    if custom == 0 {
        player_color
    } else {
        custom
    }
}

/// `reallycolor` of `Create_Render_Obj`.
pub fn is_colored(color: i32) -> bool {
    color & 0x00ff_ffff != 0
}

/// `Recolor_Mesh`'s test of the mesh name (`Container.Mesh` or `Mesh`).
pub fn is_house_color_mesh(mesh_name: &str) -> bool {
    let name = mesh_name.split_once('.').map_or(mesh_name, |(_, m)| m);
    name.get(..10)
        .is_some_and(|p| p.eq_ignore_ascii_case("HOUSECOLOR"))
}

/// `Recolor_Mesh`'s test of the texture name.
pub fn is_house_color_texture(name: &str) -> bool {
    name.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("ZHC"))
}

/// `Recolor_Vertex_Material`: `color` is `0xRRGGBB`.
pub fn recolor_material(m: &mut Material, color: i32) {
    let c = [
        ((color >> 16) & 0xff) as f32 / 255.0,
        ((color >> 8) & 0xff) as f32 / 255.0,
        (color & 0xff) as f32 / 255.0,
    ];
    m.ambient = c;
    m.diffuse = c;
}

/// `RGB_To_HSV`: hue in degrees (negative when undefined), saturation, value.
pub fn rgb_to_hsv(rgb: [f32; 3]) -> [f32; 3] {
    let max = rgb[0].max(rgb[1]).max(rgb[2]);
    let min = rgb[0].min(rgb[1]).min(rgb[2]);
    let s = if max != 0.0 { (max - min) / max } else { 0.0 };
    let h = if s == 0.0 {
        -1.0
    } else {
        let delta = max - min;
        let mut h = if rgb[0] == max {
            (rgb[1] - rgb[2]) / delta
        } else if rgb[1] == max {
            2.0 + (rgb[2] - rgb[0]) / delta
        } else {
            4.0 + (rgb[0] - rgb[1]) / delta
        };
        h *= 60.0;
        if h < 0.0 {
            h += 360.0;
        }
        h
    };
    [h, s, max]
}

/// `HSV_To_RGB`; `None` where the reference leaves the result unset (an undefined hue).
pub fn hsv_to_rgb(hsv: [f32; 3]) -> Option<[f32; 3]> {
    let [mut h, s, v] = hsv;
    if s == 0.0 {
        return Some([v, v, v]);
    }
    if h == 360.0 {
        h = 0.0;
    }
    h /= 60.0;
    let i = zh_common::math::gm_floorf(h);
    let f = h - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match i as i32 {
        0 => Some([v, t, p]),
        1 => Some([q, v, p]),
        2 => Some([p, v, t]),
        3 => Some([p, q, v]),
        4 => Some([t, p, v]),
        5 => Some([v, p, q]),
        _ => None,
    }
}

/// `Remap_Palette` on an RGBA surface (`width * height * 4` bytes, top row first) of a
/// texture named `name`: the recoloured pixels, or `None` when the texture is left as
/// it is (a name that is not `ZHC`, or whose fourth letter is neither `D` nor `A`).
pub fn recolor_texture(name: &str, rgba: &mut [u8], color: i32) -> bool {
    if !is_house_color_texture(name) {
        return false;
    }
    let (r, g, b) = (
        ((color >> 16) & 0xff) as u32,
        ((color >> 8) & 0xff) as u32,
        (color & 0xff) as u32,
    );
    match name.as_bytes().get(3).map(u8::to_ascii_lowercase) {
        Some(b'd') => {
            // The palette of sixteen pixels in the top row.
            for (y, scale) in HOUSE_COLOR_SCALE.iter().enumerate() {
                let px = &mut rgba[y * 4..y * 4 + 3];
                // `v_color` is the colour over 255 twice; the scale is the 8-bit gradient.
                let ch = |c: u32| (*scale as f32 * (c as f32 / 255.0 / 255.0) * 255.0) as u8;
                px.copy_from_slice(&[ch(r), ch(g), ch(b)]);
            }
            true
        }
        Some(b'a') => {
            let hsv_color = rgb_to_hsv([r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]);
            for px in rgba.chunks_exact_mut(4) {
                // The alpha of the texture says how much house colour shows through.
                if 255 - px[3] != 0 {
                    let mut hsv = rgb_to_hsv([
                        f32::from(px[0]) / 255.0,
                        f32::from(px[1]) / 255.0,
                        f32::from(px[2]) / 255.0,
                    ]);
                    hsv[0] = hsv_color[0];
                    hsv[1] *= hsv_color[1];
                    if let Some(rgb) = hsv_to_rgb(hsv) {
                        px[0] = (rgb[0] * 255.0) as u8;
                        px[1] = (rgb[1] * 255.0) as u8;
                        px[2] = (rgb[2] * 255.0) as u8;
                    }
                }
                px[3] = 255;
            }
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn black_means_no_colouring() {
        assert!(!is_colored(0));
        assert!(!is_colored(0xff00_0000u32 as i32));
        assert!(is_colored(0x0000_0001));
    }

    #[test]
    fn names_select_the_recoloured_parts() {
        // A custom colour wins over the player's; none (0) leaves the player's.
        assert_eq!(indicator_color(0, 0x00aa_bbcc), 0x00aa_bbcc);
        assert_eq!(indicator_color(0x0011_2233, 0x00aa_bbcc), 0x0011_2233);
        assert!(is_house_color_mesh("avtank.housecolor01"));
        assert!(is_house_color_mesh("HOUSECOLOR_flag"));
        assert!(!is_house_color_mesh("avtank.body"));
        assert!(is_house_color_texture("ZHCAvtank.tga"));
        assert!(!is_house_color_texture("avtank.tga"));
    }

    #[test]
    fn a_palette_texture_gets_a_ramp_of_the_colour() {
        let mut px = vec![9u8; 16 * 4 * 2];
        assert!(recolor_texture("zhcd_flag.tga", &mut px, 0x00ff_8000));
        // The brightest entry is the colour itself, the darkest is 35/255 of it.
        assert_eq!(&px[0..3], &[255, 128, 0]);
        assert_eq!(px[15 * 4], (35.0f32 / 255.0 * 255.0) as u8);
        // Pixels below the palette row are untouched.
        assert_eq!(px[16 * 4], 9);
    }

    #[test]
    fn an_alpha_texture_takes_the_hue_where_it_is_not_opaque() {
        // A red pixel with alpha 0 under a blue house colour becomes blue and opaque;
        // an opaque pixel keeps its colour.
        let mut px = vec![200, 0, 0, 0, 10, 20, 30, 255];
        assert!(recolor_texture("ZHCA_x.tga", &mut px, 0x0000_00ff));
        assert_eq!(px[3], 255);
        assert!(px[2] > px[0] && px[2] > px[1], "{px:?}");
        assert_eq!(&px[4..7], &[10, 20, 30]);
    }

    #[test]
    fn other_textures_are_left_alone() {
        let mut px = vec![1u8; 16];
        assert!(!recolor_texture("zhcx.tga", &mut px, 0x00ff_0000));
        assert!(!recolor_texture("tank.tga", &mut px, 0x00ff_0000));
        assert_eq!(px, vec![1u8; 16]);
    }

    #[test]
    fn hsv_round_trips() {
        let rgb = [0.8, 0.4, 0.2];
        let back = hsv_to_rgb(rgb_to_hsv(rgb)).unwrap();
        for k in 0..3 {
            assert!((rgb[k] - back[k]).abs() < 1e-5);
        }
    }

    #[test]
    fn a_house_colour_mesh_takes_the_colour() {
        let mut m = Material {
            ambient: [0.0; 3],
            diffuse: [1.0; 3],
            emissive: [0.0; 3],
            specular: [0.0; 3],
            shininess: 0.0,
            opacity: 1.0,
        };
        recolor_material(&mut m, 0x0000_80ff);
        assert_eq!(m.diffuse, m.ambient);
        assert_eq!(m.diffuse[2], 1.0);
    }
}
