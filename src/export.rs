//! Order-preserving export of catalog references.
//!
//! Export only reads originals and writes copies to a destination chosen by the
//! user. Numbered names retain album/tray order across file managers.

use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
};

use image::{DynamicImage, ImageEncoder, codecs::jpeg::JpegEncoder, imageops::FilterType};

use crate::{
    edits::{EditRecipe, apply_recipe},
    image_pipeline::{DecodeBackend, ImageRsBackend},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportSummary {
    pub destination: PathBuf,
    pub copied: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportMode {
    OriginalCopies,
    RenderedJpeg,
}

impl fmt::Display for ExportMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::OriginalCopies => "Original copies",
            Self::RenderedJpeg => "Edited JPEG",
        })
    }
}

impl ExportMode {
    pub const ALL: [Self; 2] = [Self::OriginalCopies, Self::RenderedJpeg];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizePreset {
    Original,
    LongEdge2048,
    LongEdge3840,
}

impl ResizePreset {
    pub const ALL: [Self; 3] = [Self::Original, Self::LongEdge2048, Self::LongEdge3840];

    pub fn long_edge(self) -> Option<u32> {
        match self {
            Self::Original => None,
            Self::LongEdge2048 => Some(2048),
            Self::LongEdge3840 => Some(3840),
        }
    }
}

impl fmt::Display for ResizePreset {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Original => "Full size",
            Self::LongEdge2048 => "2048 px",
            Self::LongEdge3840 => "3840 px",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportOptions {
    pub mode: ExportMode,
    pub resize: ResizePreset,
    pub jpeg_quality: u8,
    pub preserve_metadata: bool,
    pub ordered_numbering: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            mode: ExportMode::RenderedJpeg,
            resize: ResizePreset::Original,
            jpeg_quality: 90,
            preserve_metadata: true,
            ordered_numbering: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExportItem {
    pub path: PathBuf,
    pub recipe: EditRecipe,
}

pub fn copy_originals(paths: &[PathBuf], destination: &Path) -> io::Result<ExportSummary> {
    let items = paths
        .iter()
        .cloned()
        .map(|path| ExportItem {
            path,
            recipe: EditRecipe::default(),
        })
        .collect::<Vec<_>>();
    export_photos(
        &items,
        destination,
        &ExportOptions {
            mode: ExportMode::OriginalCopies,
            ..ExportOptions::default()
        },
    )
}

/// Shared export path for current selection, tray, album, or visible results.
/// Originals are only read; output is always written to a separate folder.
pub fn export_photos(
    items: &[ExportItem],
    destination: &Path,
    options: &ExportOptions,
) -> io::Result<ExportSummary> {
    fs::create_dir_all(destination)?;
    let digits = items.len().max(1).to_string().len().max(2);

    for (index, item) in items.iter().enumerate() {
        let source = &item.path;
        let original_name = source
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("photo");
        let base = if options.mode == ExportMode::RenderedJpeg {
            Path::new(original_name)
                .file_stem()
                .and_then(|name| name.to_str())
                .unwrap_or("photo")
                .to_owned()
                + ".jpg"
        } else {
            original_name.to_owned()
        };
        let output_name = if options.ordered_numbering {
            format!(
                "{:0digits$}-{}",
                index + 1,
                sanitize_filename(&base),
                digits = digits
            )
        } else {
            sanitize_filename(&base)
        };
        let output = destination.join(output_name);
        match options.mode {
            ExportMode::OriginalCopies => {
                fs::copy(source, output)?;
            }
            ExportMode::RenderedJpeg => render_jpeg(item, &output, options)?,
        }
    }

    Ok(ExportSummary {
        destination: destination.to_owned(),
        copied: items.len(),
    })
}

fn render_jpeg(item: &ExportItem, output: &Path, options: &ExportOptions) -> io::Result<()> {
    let decoded = ImageRsBackend
        .decode(&item.path)
        .map_err(io::Error::other)?;
    let rgba = image::RgbaImage::from_raw(decoded.width, decoded.height, decoded.rgba)
        .ok_or_else(|| io::Error::other("decoder returned invalid pixels"))?;
    let mut rendered = apply_recipe(DynamicImage::ImageRgba8(rgba), &item.recipe);
    if let Some(max_edge) = options.resize.long_edge() {
        let edge = rendered.width().max(rendered.height());
        if edge > max_edge {
            let scale = max_edge as f64 / edge as f64;
            rendered = rendered.resize_exact(
                (rendered.width() as f64 * scale).round().max(1.0) as u32,
                (rendered.height() as f64 * scale).round().max(1.0) as u32,
                FilterType::Lanczos3,
            );
        }
    }
    let rgb = rendered.into_rgb8();
    let mut encoded = Vec::new();
    JpegEncoder::new_with_quality(&mut encoded, options.jpeg_quality.clamp(1, 100))
        .write_image(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )
        .map_err(io::Error::other)?;
    if options.preserve_metadata
        && let Some(exif) = jpeg_exif_segment(&fs::read(&item.path)?)
    {
        encoded.splice(2..2, exif);
    }
    fs::write(output, encoded)
}

fn jpeg_exif_segment(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.get(..2) != Some(&[0xff, 0xd8]) {
        return None;
    }
    let mut offset = 2;
    while offset + 4 <= bytes.len() && bytes[offset] == 0xff {
        let marker = bytes[offset + 1];
        if marker == 0xda || marker == 0xd9 {
            break;
        }
        let length = u16::from_be_bytes([bytes[offset + 2], bytes[offset + 3]]) as usize;
        let end = offset.checked_add(2 + length)?;
        if end > bytes.len() || length < 2 {
            break;
        }
        if marker == 0xe1 && bytes.get(offset + 4..offset + 10) == Some(b"Exif\0\0") {
            let mut segment = bytes[offset..end].to_vec();
            normalize_exif_orientation(&mut segment);
            return Some(segment);
        }
        offset = end;
    }
    None
}

/// Rendered pixels are already upright, so preserved EXIF must not ask readers
/// to apply the source orientation a second time.
fn normalize_exif_orientation(segment: &mut [u8]) {
    let Some(tiff) = segment.get_mut(10..) else {
        return;
    };
    let little_endian = match tiff.get(..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => return,
    };
    let read_u16 = |bytes: &[u8]| {
        if little_endian {
            u16::from_le_bytes([bytes[0], bytes[1]])
        } else {
            u16::from_be_bytes([bytes[0], bytes[1]])
        }
    };
    let read_u32 = |bytes: &[u8]| {
        if little_endian {
            u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
        } else {
            u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
        }
    };
    let Some(ifd_offset_bytes) = tiff.get(4..8) else {
        return;
    };
    let ifd_offset = read_u32(ifd_offset_bytes) as usize;
    let Some(count_bytes) = tiff.get(ifd_offset..ifd_offset + 2) else {
        return;
    };
    let count = read_u16(count_bytes) as usize;
    for index in 0..count {
        let entry = ifd_offset + 2 + index * 12;
        let Some(bytes) = tiff.get(entry..entry + 12) else {
            return;
        };
        if read_u16(&bytes[0..2]) == 0x0112
            && read_u16(&bytes[2..4]) == 3
            && read_u32(&bytes[4..8]) == 1
        {
            let orientation = if little_endian {
                1_u16.to_le_bytes()
            } else {
                1_u16.to_be_bytes()
            };
            tiff[entry + 8..entry + 10].copy_from_slice(&orientation);
            return;
        }
    }
}

fn sanitize_filename(name: &str) -> String {
    let sanitized = name
        .chars()
        .map(|character| {
            if matches!(character, '/' | '\\' | ':' | '\0') {
                '_'
            } else {
                character
            }
        })
        .collect::<String>();
    if sanitized.is_empty() {
        "photo".to_owned()
    } else {
        sanitized
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_originals_with_ordered_names() {
        let directory = tempfile::tempdir().unwrap();
        let originals = directory.path().join("originals");
        let output = directory.path().join("export");
        fs::create_dir(&originals).unwrap();
        let second = originals.join("second.jpg");
        let first = originals.join("first.jpg");
        fs::write(&second, b"second").unwrap();
        fs::write(&first, b"first").unwrap();

        let summary = copy_originals(&[second, first], &output).unwrap();

        assert_eq!(summary.copied, 2);
        assert_eq!(fs::read(output.join("01-second.jpg")).unwrap(), b"second");
        assert_eq!(fs::read(output.join("02-first.jpg")).unwrap(), b"first");
    }

    #[test]
    fn rendered_export_applies_recipe_resize_quality_and_numbering_options() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.png");
        let output = directory.path().join("export");
        image::RgbImage::from_fn(8, 4, |x, _| image::Rgb([(x * 20) as u8, 40, 10]))
            .save(&source)
            .unwrap();
        let options = ExportOptions {
            resize: ResizePreset::LongEdge2048,
            jpeg_quality: 72,
            preserve_metadata: false,
            ordered_numbering: false,
            ..ExportOptions::default()
        };
        export_photos(
            &[ExportItem {
                path: source,
                recipe: EditRecipe {
                    quarter_turns: 1,
                    ..EditRecipe::default()
                },
            }],
            &output,
            &options,
        )
        .unwrap();

        let rendered = image::open(output.join("source.jpg")).unwrap();
        assert_eq!((rendered.width(), rendered.height()), (4, 8));
    }

    #[test]
    fn original_copy_mode_never_reencodes_source() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.jpg");
        fs::write(&source, b"original bytes").unwrap();
        export_photos(
            &[ExportItem {
                path: source,
                recipe: EditRecipe {
                    exposure: 2.0,
                    ..EditRecipe::default()
                },
            }],
            &directory.path().join("out"),
            &ExportOptions {
                mode: ExportMode::OriginalCopies,
                ..ExportOptions::default()
            },
        )
        .unwrap();
        assert_eq!(
            fs::read(directory.path().join("out/01-source.jpg")).unwrap(),
            b"original bytes"
        );
    }

    #[test]
    fn preserved_exif_orientation_is_normalized_for_rendered_pixels() {
        let mut segment = vec![0xff, 0xe1, 0, 0];
        segment.extend_from_slice(b"Exif\0\0");
        segment.extend_from_slice(b"II*\0\x08\0\0\0");
        segment.extend_from_slice(&1_u16.to_le_bytes());
        segment.extend_from_slice(&0x0112_u16.to_le_bytes());
        segment.extend_from_slice(&3_u16.to_le_bytes());
        segment.extend_from_slice(&1_u32.to_le_bytes());
        segment.extend_from_slice(&6_u16.to_le_bytes());
        segment.extend_from_slice(&0_u16.to_le_bytes());
        segment.extend_from_slice(&0_u32.to_le_bytes());

        normalize_exif_orientation(&mut segment);

        assert_eq!(u16::from_le_bytes([segment[28], segment[29]]), 1);
    }
}
