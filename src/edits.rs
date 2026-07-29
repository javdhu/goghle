//! Versioned, non-destructive photo edit recipes and their render operations.
//!
//! Recipes are applied after the decoder normalizes EXIF orientation. Crop
//! coordinates therefore always describe the upright image seen by the user.

use image::{DynamicImage, RgbaImage, imageops};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormalizedCrop {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl NormalizedCrop {
    pub fn clamped(self) -> Self {
        let x = self.x.clamp(0.0, 0.999);
        let y = self.y.clamp(0.0, 0.999);
        Self {
            x,
            y,
            width: self.width.clamp(0.001, 1.0 - x),
            height: self.height.clamp(0.001, 1.0 - y),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditRecipe {
    pub version: u32,
    /// Clockwise quarter turns after EXIF orientation.
    pub quarter_turns: u8,
    pub crop: Option<NormalizedCrop>,
    /// Stops, from -2 through +2.
    pub exposure: f32,
    /// Percent, from -100 through +100.
    pub contrast: f32,
    /// Percent, from -100 through +100.
    pub warmth: f32,
    /// Percent, from -100 through +100.
    pub saturation: f32,
    /// Deterministic luminance/color correction calculated at render time.
    pub auto_fix: bool,
}

impl Default for EditRecipe {
    fn default() -> Self {
        Self {
            version: 1,
            quarter_turns: 0,
            crop: None,
            exposure: 0.0,
            contrast: 0.0,
            warmth: 0.0,
            saturation: 0.0,
            auto_fix: false,
        }
    }
}

impl EditRecipe {
    pub fn is_original(&self) -> bool {
        self == &Self::default()
    }

    pub fn rotate_left(&mut self) {
        self.quarter_turns = (self.quarter_turns + 3) % 4;
    }

    pub fn rotate_right(&mut self) {
        self.quarter_turns = (self.quarter_turns + 1) % 4;
    }

    pub fn normalized(mut self) -> Self {
        self.version = 1;
        self.quarter_turns %= 4;
        self.crop = self.crop.map(NormalizedCrop::clamped);
        self.exposure = self.exposure.clamp(-2.0, 2.0);
        self.contrast = self.contrast.clamp(-100.0, 100.0);
        self.warmth = self.warmth.clamp(-100.0, 100.0);
        self.saturation = self.saturation.clamp(-100.0, 100.0);
        self
    }
}

pub fn apply_recipe(image: DynamicImage, recipe: &EditRecipe) -> DynamicImage {
    let recipe = recipe.clone().normalized();
    // The overwhelmingly common case is an untouched photo; skip the whole
    // pixel pipeline instead of running an identity pass over every pixel.
    if recipe.is_original() {
        return image;
    }
    let mut rgba = image.into_rgba8();

    if let Some(crop) = recipe.crop {
        let (width, height) = rgba.dimensions();
        let x = (crop.x * width as f32).round() as u32;
        let y = (crop.y * height as f32).round() as u32;
        let crop_width = (crop.width * width as f32)
            .round()
            .max(1.0)
            .min((width - x).max(1) as f32) as u32;
        let crop_height = (crop.height * height as f32)
            .round()
            .max(1.0)
            .min((height - y).max(1) as f32) as u32;
        rgba = imageops::crop_imm(&rgba, x, y, crop_width, crop_height).to_image();
    }

    rgba = match recipe.quarter_turns {
        1 => imageops::rotate90(&rgba),
        2 => imageops::rotate180(&rgba),
        3 => imageops::rotate270(&rgba),
        _ => rgba,
    };

    tune_pixels(&mut rgba, &recipe);
    DynamicImage::ImageRgba8(rgba)
}

fn tune_pixels(image: &mut RgbaImage, recipe: &EditRecipe) {
    // Crop/rotate-only recipes need no per-pixel tone pass.
    if !recipe.auto_fix
        && recipe.exposure == 0.0
        && recipe.contrast == 0.0
        && recipe.warmth == 0.0
        && recipe.saturation == 0.0
    {
        return;
    }
    let auto_exposure = if recipe.auto_fix {
        let mean = image
            .pixels()
            .map(|pixel| {
                0.2126 * pixel[0] as f32 + 0.7152 * pixel[1] as f32 + 0.0722 * pixel[2] as f32
            })
            .sum::<f32>()
            / image.width().saturating_mul(image.height()).max(1) as f32;
        (128.0 / mean.max(1.0)).log2().clamp(-0.75, 0.75)
    } else {
        0.0
    };
    let exposure = 2.0_f32.powf(recipe.exposure + auto_exposure);
    let contrast = (recipe.contrast + if recipe.auto_fix { 8.0 } else { 0.0 }) / 100.0;
    let saturation = 1.0 + recipe.saturation / 100.0;
    let warmth = recipe.warmth / 100.0;

    for pixel in image.pixels_mut() {
        let mut r = pixel[0] as f32 * exposure;
        let mut g = pixel[1] as f32 * exposure;
        let mut b = pixel[2] as f32 * exposure;
        r += 32.0 * warmth;
        b -= 32.0 * warmth;
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        r = luma + (r - luma) * saturation;
        g = luma + (g - luma) * saturation;
        b = luma + (b - luma) * saturation;
        r = (r - 128.0) * (1.0 + contrast) + 128.0;
        g = (g - 128.0) * (1.0 + contrast) + 128.0;
        b = (b - 128.0) * (1.0 + contrast) + 128.0;
        pixel[0] = r.round().clamp(0.0, 255.0) as u8;
        pixel[1] = g.round().clamp(0.0, 255.0) as u8;
        pixel[2] = b.round().clamp(0.0, 255.0) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recipe_json_round_trip_and_defaults_are_stable() {
        let recipe = EditRecipe {
            quarter_turns: 3,
            crop: Some(NormalizedCrop {
                x: 0.1,
                y: 0.2,
                width: 0.7,
                height: 0.6,
            }),
            exposure: 0.4,
            warmth: -12.0,
            auto_fix: true,
            ..EditRecipe::default()
        };
        let json = serde_json::to_string(&recipe).unwrap();
        assert_eq!(serde_json::from_str::<EditRecipe>(&json).unwrap(), recipe);
        assert_eq!(
            serde_json::from_str::<EditRecipe>(r#"{"quarter_turns":1}"#).unwrap(),
            EditRecipe {
                quarter_turns: 1,
                ..EditRecipe::default()
            }
        );
    }

    #[test]
    fn recipe_rotation_is_applied_after_upright_decode() {
        let upright = DynamicImage::ImageRgba8(RgbaImage::new(2, 3));
        let rendered = apply_recipe(
            upright,
            &EditRecipe {
                quarter_turns: 1,
                ..EditRecipe::default()
            },
        );
        assert_eq!((rendered.width(), rendered.height()), (3, 2));
    }
}
