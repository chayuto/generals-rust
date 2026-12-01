//! `MappedImage` (`Image::m_imageFieldParseTable`, `vendor/GeneralsX/Core/GameEngine/Source/
//! GameClient/System/Image.cpp` line 44, `INI::parseMappedImageDefinition`) and `Animation`
//! (`Anim2DTemplate::s_anim2DFieldParseTable`, `.../System/Anim2D.cpp` line 76,
//! `INI::parseAnim2DDefinition`).

use std::collections::BTreeMap;

use zh_common::ini::{IniError, IniReader, SEPS_DEFAULT};
use zh_common::math::{Coord2D, ICoord2D, Region2D};
use zh_common::types::{Bool, Int, UnsignedInt, UnsignedShort};

pub const IMAGE_STATUS_NAMES: [&str; 2] = ["ROTATED_90_CLOCKWISE", "RAW_TEXTURE"];
pub const IMAGE_STATUS_ROTATED_90_CLOCKWISE: UnsignedInt = 1;
pub const ANIM_2D_MODE_NAMES: [&str; 7] = [
    "NONE",
    "ONCE",
    "ONCE_BACKWARDS",
    "LOOP",
    "LOOP_BACKWARDS",
    "PING_PONG",
    "PING_PONG_BACKWARDS",
];
/// `ANIM_2D_LOOP`.
const ANIM_2D_LOOP: Int = 3;

/// `Image`, as `MappedImage` fills it.
#[derive(Debug, Clone, PartialEq)]
pub struct MappedImage {
    pub name: String,
    pub filename: String,
    pub texture_size: ICoord2D,
    pub uv_coords: Region2D,
    pub image_size: ICoord2D,
    pub status: UnsignedInt,
}

impl MappedImage {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            filename: String::new(),
            texture_size: ICoord2D { x: 0, y: 0 },
            uv_coords: Region2D {
                lo: Coord2D { x: 0.0, y: 0.0 },
                hi: Coord2D { x: 1.0, y: 1.0 },
            },
            image_size: ICoord2D { x: 0, y: 0 },
            status: 0,
        }
    }

    /// `initFromINI(image, image->getFieldParse())`.
    pub fn parse_block(&mut self, ini: &mut IniReader<'_>) -> Result<(), IniError> {
        ini.read_block_fields(|field, ini| {
            let is = |k: &str| field.eq_ignore_ascii_case(k);
            if is("Texture") {
                ini.parse_ascii_string(&mut self.filename)?;
            } else if is("TextureWidth") {
                ini.parse_int(&mut self.texture_size.x)?;
            } else if is("TextureHeight") {
                ini.parse_int(&mut self.texture_size.y)?;
            } else if is("Coords") {
                self.parse_coords(ini)?;
            } else if is("Status") {
                ini.parse_bit_string32(&mut self.status, &IMAGE_STATUS_NAMES)?;
                if self.status & IMAGE_STATUS_ROTATED_90_CLOCKWISE != 0 {
                    let ICoord2D { x, y } = self.image_size;
                    self.image_size = ICoord2D { x: y, y: x };
                }
            } else {
                return Err(IniError::UnknownToken);
            }
            Ok(())
        })
    }

    /// `Image::parseImageCoords`: `Left:a Top:b Right:c Bottom:d`.
    fn parse_coords(&mut self, ini: &mut IniReader<'_>) -> Result<(), IniError> {
        let left = IniReader::scan_int(ini.next_sub_token("Left")?)?;
        let top = IniReader::scan_int(ini.next_sub_token("Top")?)?;
        let right = IniReader::scan_int(ini.next_sub_token("Right")?)?;
        let bottom = IniReader::scan_int(ini.next_sub_token("Bottom")?)?;
        let mut uv = Region2D {
            lo: Coord2D {
                x: left as f32,
                y: top as f32,
            },
            hi: Coord2D {
                x: right as f32,
                y: bottom as f32,
            },
        };
        if self.texture_size.x != 0 {
            uv.lo.x /= self.texture_size.x as f32;
            uv.hi.x /= self.texture_size.x as f32;
        }
        if self.texture_size.y != 0 {
            uv.lo.y /= self.texture_size.y as f32;
            uv.hi.y /= self.texture_size.y as f32;
        }
        self.uv_coords = uv;
        self.image_size = ICoord2D {
            x: right - left,
            y: bottom - top,
        };
        Ok(())
    }
}

/// `ImageCollection`: images by lower-cased name (`nameToLowercaseKey`).
#[derive(Debug, Clone, Default)]
pub struct ImageCollection {
    pub images: BTreeMap<String, MappedImage>,
}

impl ImageCollection {
    pub fn find(&self, name: &str) -> Option<&MappedImage> {
        self.images.get(&name.to_ascii_lowercase())
    }

    /// `INI::parseMappedImageDefinition`: the name is read from the header line.
    pub fn parse_definition(&mut self, ini: &mut IniReader<'_>) -> Result<(), IniError> {
        let name = ini.next_token(SEPS_DEFAULT)?.to_owned();
        let image = self
            .images
            .entry(name.to_ascii_lowercase())
            .or_insert_with(|| MappedImage::new(&name));
        image.parse_block(ini)
    }
}

/// `Anim2DTemplate`; frames are mapped image names.
#[derive(Debug, Clone, PartialEq)]
pub struct Anim2DTemplate {
    pub name: String,
    /// `NUM_FRAMES_INVALID` (0) until `NumberImages`.
    pub num_frames: UnsignedShort,
    /// The images stored so far, in slot order; `None` slots are unset.
    pub images: Vec<Option<String>>,
    pub anim_mode: Int,
    pub frames_between_updates: UnsignedShort,
    pub randomize_start_frame: Bool,
}

impl Anim2DTemplate {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            num_frames: 0,
            images: Vec::new(),
            anim_mode: ANIM_2D_LOOP,
            frames_between_updates: 0,
            randomize_start_frame: 0,
        }
    }

    /// `Anim2DTemplate::storeImage`.
    fn store_image(&mut self, image: &str) -> Result<(), IniError> {
        match self.images.iter_mut().find(|slot| slot.is_none()) {
            Some(slot) => {
                *slot = Some(image.to_owned());
                Ok(())
            }
            None => Err(IniError::InvalidData),
        }
    }

    /// `initFromINI(animTemplate, animTemplate->getFieldParse())`. `images` resolves names.
    pub fn parse_block(
        &mut self,
        ini: &mut IniReader<'_>,
        images: &ImageCollection,
    ) -> Result<(), IniError> {
        ini.read_block_fields(|field, ini| {
            let is = |k: &str| field.eq_ignore_ascii_case(k);
            if is("NumberImages") {
                let mut n: UnsignedInt = 0;
                ini.parse_unsigned_int(&mut n)?;
                if n < 1 {
                    return Err(IniError::InvalidData);
                }
                self.num_frames = n as UnsignedShort;
                self.images = vec![None; self.num_frames as usize];
            } else if is("Image") {
                let token = ini.next_token(SEPS_DEFAULT)?.to_owned();
                // An unknown image is stored as null, which `storeImage` ignores.
                if let Some(image) = images.find(&token) {
                    self.store_image(&image.name)?;
                }
            } else if is("ImageSequence") {
                if self.num_frames == 0 {
                    return Err(IniError::InvalidData);
                }
                let base = ini.next_ascii_string()?;
                for i in 0..self.num_frames {
                    let name = format!("{base}{i:03}");
                    let image = images.find(&name).ok_or(IniError::InvalidData)?;
                    self.store_image(&image.name)?;
                }
            } else if is("AnimationMode") {
                ini.parse_index_list(&mut self.anim_mode, &ANIM_2D_MODE_NAMES)?;
            } else if is("AnimationDelay") {
                ini.parse_duration_unsigned_short(&mut self.frames_between_updates)?;
            } else if is("RandomizeStartFrame") {
                ini.parse_bool(&mut self.randomize_start_frame)?;
            } else {
                return Err(IniError::UnknownToken);
            }
            Ok(())
        })
    }
}
