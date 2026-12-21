//! Reads pictures and SVG drawings, crops them and saves them in the size that an output needs.
use std::{borrow::Cow, fs, io::Cursor, path::Path, sync::Arc};

use anyhow::{Context, Result, anyhow, bail};
use image::{
    DynamicImage, ImageDecoder, ImageFormat, ImageReader, Rgba, RgbaImage,
    codecs::jpeg::JpegEncoder, imageops::FilterType,
};
use resvg::{tiny_skia, usvg};

use crate::config::Slot;

pub struct Encoded {
    pub bytes: Vec<u8>,
    pub extension: &'static str,
    pub width: u32,
    pub height: u32,
}

impl Encoded {
    pub fn mime(&self) -> &'static str {
        if self.extension == "png" {
            "image/png"
        } else {
            "image/jpeg"
        }
    }
}

/// `width` is the size for drawings, which have none of their own.
pub fn open(path: &Path, width: u32) -> Result<DynamicImage> {
    let kind = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    if !path.is_file() {
        bail!(
            "cannot find the picture {}. Files in that folder: {}",
            path.display(),
            neighbors(path)
        );
    }
    match kind.as_str() {
        "svg" => drawing(path, width),
        "heic" | "heif" => bail!(
            "{} is an iPhone picture in HEIC format. Convert it to JPEG first. On a Mac: sips -s format jpeg in.heic --out out.jpg",
            path.display()
        ),
        _ => photo(path),
    }
}

/// The names of the files next to `path`
fn neighbors(path: &Path) -> String {
    let mut names: Vec<_> = fs::read_dir(path.parent().unwrap_or(Path::new(".")))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    if names.is_empty() {
        "none".into()
    } else {
        names.join(", ")
    }
}

fn photo(path: &Path) -> Result<DynamicImage> {
    let mut decoder = ImageReader::open(path)?
        .with_guessed_format()?
        .into_decoder()
        .with_context(|| {
            format!(
                "cannot read the picture {}. Use JPEG, PNG, WebP, GIF or SVG",
                path.display()
            )
        })?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image)
}

fn drawing(path: &Path, width: u32) -> Result<DynamicImage> {
    let mut options = usvg::Options {
        resources_dir: path.parent().map(Into::into),
        font_family: "Gelasio".into(),
        ..Default::default()
    };
    let fonts = Arc::make_mut(&mut options.fontdb);
    crate::pdf::FONTS
        .iter()
        .for_each(|font| fonts.load_font_data(font.to_vec()));
    let tree = usvg::Tree::from_data(&fs::read(path)?, &options)
        .with_context(|| format!("{} is not a valid SVG", path.display()))?;
    let scale = width as f32 / tree.size().width();
    let height = (tree.size().height() * scale).round().max(1.0) as u32;
    let mut pixels = tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| anyhow!("{} has no usable size", path.display()))?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixels.as_mut(),
    );
    let image = RgbaImage::from_fn(width, height, |x, y| {
        let color = pixels.pixel(x, y).unwrap().demultiply();
        Rgba([color.red(), color.green(), color.blue(), color.alpha()])
    });
    Ok(image.into())
}

pub fn crop(image: DynamicImage, slot: &Slot) -> DynamicImage {
    let Some(ratio) = slot.ratio.filter(|ratio| *ratio > 0.0) else {
        return image;
    };
    let (width, height) = (image.width() as f64, image.height() as f64);
    let (w, h) = (width.min(height * ratio), height.min(width / ratio));
    let at = |free: f64, focus: f64| (free * focus.clamp(0.0, 1.0)).round() as u32;
    image.crop_imm(
        at(width - w, slot.focus[0]),
        at(height - h, slot.focus[1]),
        (w.round() as u32).max(1),
        (h.round() as u32).max(1),
    )
}

/// Puts the picture on a plain color, so that mail programs cannot show another color through it.
pub fn flatten(image: &DynamicImage, color: &str) -> DynamicImage {
    let part = |i: usize| u8::from_str_radix(&color[i..i + 2], 16).unwrap_or(255);
    let mut out = RgbaImage::from_pixel(
        image.width(),
        image.height(),
        Rgba([part(1), part(3), part(5), 255]),
    );
    image::imageops::overlay(&mut out, image, 0, 0);
    DynamicImage::ImageRgba8(out)
}

/// Saves as PNG where that is about as small, because it keeps plain colors exact. Everything else becomes a JPEG.
pub fn encode(image: &DynamicImage, most: u32) -> Result<Encoded> {
    let image = shrink(image, most);
    let clear = image.to_rgba8().pixels().any(|pixel| pixel[3] < 255);
    let png = png(&image, clear)?;
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 86).encode_image(&image.to_rgb8())?;
    let (bytes, extension) = if clear || is_about_as_small(png.len(), jpeg.len()) {
        (png, "png")
    } else {
        (jpeg, "jpg")
    };
    Ok(Encoded {
        bytes,
        extension,
        width: image.width(),
        height: image.height(),
    })
}

fn shrink(image: &DynamicImage, most: u32) -> Cow<'_, DynamicImage> {
    if image.width() > most {
        Cow::Owned(image.resize(most, u32::MAX, FilterType::Lanczos3))
    } else {
        Cow::Borrowed(image)
    }
}

fn png(image: &DynamicImage, clear: bool) -> Result<Vec<u8>> {
    let mut png = Cursor::new(Vec::new());
    if clear {
        image.write_to(&mut png, ImageFormat::Png)?;
    } else {
        image.to_rgb8().write_to(&mut png, ImageFormat::Png)?;
    }
    Ok(png.into_inner())
}

fn is_about_as_small(png: usize, jpeg: usize) -> bool {
    png < jpeg * 5 / 4
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crops_around_the_focus() {
        let image = DynamicImage::new_rgb8(100, 200);
        let slot = |focus| Slot {
            file: String::new(),
            alt: String::new(),
            ratio: Some(2.0),
            focus,
        };
        let cropped = crop(image, &slot([0.5, 1.0]));
        assert_eq!((cropped.width(), cropped.height()), (100, 50));
    }
}
