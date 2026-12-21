//! Reads pictures and SVG drawings, crops them and saves them in the size that an output needs.
use std::{borrow::Cow, fs, io::Cursor, path::Path, sync::Arc};

use anyhow::{Context, Result, anyhow, bail};
use image::{
    DynamicImage, ImageDecoder, ImageFormat, ImageReader, Rgba, RgbaImage,
    codecs::jpeg::JpegEncoder, imageops::FilterType,
};
use resvg::{tiny_skia, usvg};

use crate::{
    build::fonts::FONTS,
    config::{Artwork, Color, Layout, Slot},
};

/// A picture that is ready for an output
pub struct Picture {
    /// The name that the output uses, such as "top.jpg"
    pub name: String,
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl Picture {
    /// The artwork of a slot, if the layout has that slot
    pub fn of_slot(pictures: &[Picture], layout: Layout, slot: Slot) -> Option<&Picture> {
        let is_slot = |picture: &&Picture| {
            let stem = picture.name.rsplit_once('.').map_or("", |(stem, _)| stem);
            stem == slot.name()
        };
        pictures
            .iter()
            .filter(|_| layout.slots().contains(&slot))
            .find(is_slot)
    }

    pub fn mime(&self) -> &'static str {
        if self.name.ends_with(".png") {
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
        _ => photo(path).with_context(|| {
            format!(
                "cannot read the picture {}. Use JPEG, PNG, WebP, GIF or SVG",
                path.display()
            )
        }),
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
    let mut decoder = decoder(path)?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image)
}

fn decoder(path: &Path) -> Result<impl ImageDecoder> {
    let reader = ImageReader::open(path)?.with_guessed_format()?;
    Ok(reader.into_decoder()?)
}

fn drawing(path: &Path, width: u32) -> Result<DynamicImage> {
    let mut options = usvg::Options {
        resources_dir: path.parent().map(Into::into),
        ..Default::default()
    };
    // usvg would also fall back to Gelasio, the first font, but only by chance.
    options.font_family = "Gelasio".into();
    let fonts = Arc::make_mut(&mut options.fontdb);
    FONTS
        .iter()
        .for_each(|font| fonts.load_font_data(font.to_vec()));
    // Text with any other font would not be drawn.
    fonts.set_serif_family("Gelasio");
    fonts.set_sans_serif_family("Arimo");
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

pub fn crop(image: DynamicImage, artwork: &Artwork) -> DynamicImage {
    let Some(ratio) = artwork.ratio.map(|ratio| ratio.get()) else {
        return image;
    };
    let [x, y] = artwork.focus.get();
    let (width, height) = (image.width() as f64, image.height() as f64);
    let (w, h) = (width.min(height * ratio), height.min(width / ratio));
    let at = |free: f64, focus: f64| (free * focus).round() as u32;
    image.crop_imm(
        at(width - w, x),
        at(height - h, y),
        (w.round() as u32).max(1),
        (h.round() as u32).max(1),
    )
}

/// Puts the picture on a plain color, so that mail programs cannot show another color through it.
pub fn flatten(image: &DynamicImage, color: &Color) -> DynamicImage {
    let [red, green, blue] = color.rgb();
    let mut out =
        RgbaImage::from_pixel(image.width(), image.height(), Rgba([red, green, blue, 255]));
    image::imageops::overlay(&mut out, image, 0, 0);
    DynamicImage::ImageRgba8(out)
}

/// Saves as PNG where that is about as small, because it keeps plain colors exact. Everything else becomes a JPEG.
/// `name` has no ending yet, and `most` is the largest width.
pub fn encode(name: &str, image: &DynamicImage, most: u32) -> Result<Picture> {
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
    Ok(Picture {
        name: format!("{name}.{extension}"),
        bytes,
        width: image.width(),
        height: image.height(),
    })
}

fn shrink(image: &DynamicImage, most: u32) -> Cow<'_, DynamicImage> {
    let width = image.width().min(most);
    if width == image.width() {
        Cow::Borrowed(image)
    } else {
        Cow::Owned(image.resize(width, u32::MAX, FilterType::Lanczos3))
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
    use image::ImageEncoder;

    use super::*;

    fn artwork(ratio: Option<f64>, focus: [f64; 2]) -> Artwork {
        let json = serde_json::json!({"file": "", "ratio": ratio, "focus": focus});
        serde_json::from_value(json).unwrap()
    }

    /// The size of the crop and the color at its upper left corner, which holds the original place
    fn cropped(artwork: &Artwork) -> (u32, u32, [u8; 2]) {
        let image = RgbaImage::from_fn(100, 200, |x, y| Rgba([x as u8, y as u8, 0, 255]));
        let image = crop(image.into(), artwork).to_rgba8();
        let corner = image.get_pixel(0, 0);
        (image.width(), image.height(), [corner[0], corner[1]])
    }

    #[test]
    fn crops_around_the_focus() {
        for (ratio, focus, expected) in [
            (Some(2.0), [0.5, 1.0], (100, 50, [0, 150])),
            (Some(2.0), [0.5, 0.2], (100, 50, [0, 30])),
            (Some(0.25), [0.5, 0.5], (50, 200, [25, 0])),
            (Some(0.25), [1.0, 0.5], (50, 200, [50, 0])),
            (Some(0.5), [1.0, 1.0], (100, 200, [0, 0])),
            (None, [1.0, 1.0], (100, 200, [0, 0])),
            (Some(1000.0), [0.0, 0.0], (100, 1, [0, 0])),
        ] {
            assert_eq!(cropped(&artwork(ratio, focus)), expected);
        }
    }

    #[test]
    fn fills_clear_parts_with_the_color() {
        let image = RgbaImage::from_fn(2, 1, |x, _| Rgba([200, 100, 50, 255 * x as u8]));
        let image = flatten(&image.into(), &"#102030".parse().unwrap()).to_rgba8();
        assert_eq!(image.dimensions(), (2, 1));
        assert_eq!(image.get_pixel(0, 0).0, [16, 32, 48, 255]);
        assert_eq!(image.get_pixel(1, 0).0, [200, 100, 50, 255]);
    }

    /// A picture that a JPEG saves in fewer bytes than a PNG
    fn noise(width: u32, height: u32) -> DynamicImage {
        let mut value = 1u32;
        DynamicImage::ImageRgb8(image::RgbImage::from_fn(width, height, |_, _| {
            value = value.wrapping_mul(1_103_515_245).wrapping_add(12345);
            image::Rgb([
                (value >> 16) as u8,
                (value >> 20) as u8,
                (value >> 24) as u8,
            ])
        }))
    }

    #[test]
    fn saves_in_the_smaller_format() {
        let photo = encode("a", &noise(60, 40), 60).unwrap();
        assert_eq!((photo.name.as_str(), photo.mime()), ("a.jpg", "image/jpeg"));
        assert!(photo.bytes.starts_with(b"\xff\xd8"));
        let plain = encode("a", &DynamicImage::new_rgb8(60, 40), 60).unwrap();
        assert_eq!((plain.name.as_str(), plain.mime()), ("a.png", "image/png"));
        assert!(plain.bytes.starts_with(b"\x89PNG"));
        let saved = image::load_from_memory(&plain.bytes).unwrap();
        assert!(!saved.color().has_alpha());

        assert!(is_about_as_small(124, 100));
        assert!(!is_about_as_small(125, 100));
    }

    #[test]
    fn keeps_clear_parts() {
        let mut image = noise(60, 40).to_rgba8();
        image.get_pixel_mut(3, 3)[3] = 254;
        let saved = encode("a", &image.clone().into(), 60).unwrap();
        assert_eq!(saved.name, "a.png");
        assert_eq!(
            image::load_from_memory(&saved.bytes).unwrap().to_rgba8(),
            image
        );
    }

    #[test]
    fn makes_pictures_smaller_but_not_larger() {
        for (most, size) in [(30, (30, 20)), (60, (60, 40)), (100, (60, 40))] {
            let saved = encode("a", &noise(60, 40), most).unwrap();
            assert_eq!((saved.width, saved.height), size);
            let image = image::load_from_memory(&saved.bytes).unwrap();
            assert_eq!((image.width(), image.height()), size);
        }
    }

    fn open_file(name: &str, content: &[u8]) -> Result<DynamicImage> {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join(name), content).unwrap();
        open(&folder.path().join(name), 80)
    }

    #[test]
    fn draws_an_svg() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="20" height="20" fill="#102030"/><rect x="20" width="20" height="20" fill="#ff0000" opacity="0.5"/><rect y="19" width="40" height="1" fill="#ffffff"/></svg>"##;
        let image = open_file("a.SVG", svg).unwrap().to_rgba8();
        assert_eq!(image.dimensions(), (80, 40));
        assert_eq!(image.get_pixel(10, 10).0, [16, 32, 48, 255]);
        assert_eq!(image.get_pixel(70, 10).0, [255, 0, 0, 128]);
        assert_eq!(image.get_pixel(10, 39).0, [255, 255, 255, 255]);
    }

    #[test]
    fn draws_letters_with_the_fonts_of_the_program() {
        for font in [
            "",
            "font-family='Georgia, serif'",
            "font-family='sans-serif'",
        ] {
            let svg = format!(
                "<svg xmlns='http://www.w3.org/2000/svg' width='40' height='20'><text x='5' y='15' {font}>W</text></svg>"
            );
            let image = open_file("a.svg", svg.as_bytes()).unwrap().to_rgba8();
            assert!(image.pixels().any(|pixel| pixel[3] > 200), "{font}");
        }
    }

    #[test]
    fn draws_the_pictures_of_an_svg() {
        let folder = tempfile::tempdir().unwrap();
        noise(8, 8).save(folder.path().join("b.png")).unwrap();
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='8' height='8'><image href='b.png' width='8' height='8'/></svg>";
        fs::write(folder.path().join("a.svg"), svg).unwrap();
        let image = open(&folder.path().join("a.svg"), 8).unwrap().to_rgba8();
        assert_eq!(image.get_pixel(4, 4)[3], 255);
    }

    #[test]
    fn turns_a_photo_upright() {
        // EXIF with only the orientation 6, which cameras write for an upright photo
        let exif = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        let mut bytes = Vec::new();
        let mut encoder = JpegEncoder::new(&mut bytes);
        encoder.set_exif_metadata(exif.to_vec()).unwrap();
        encoder.encode_image(&noise(60, 40)).unwrap();
        let image = open_file("a.jpg", &bytes).unwrap();
        assert_eq!((image.width(), image.height()), (40, 60));
    }

    #[test]
    fn says_why_a_picture_cannot_be_read() {
        let error = |name: &str, content: &[u8]| open_file(name, content).unwrap_err().to_string();
        assert!(error("a.heic", b"").contains("Convert it to JPEG first"));
        assert!(error("a.HEIF", b"").contains("Convert it to JPEG first"));
        assert!(error("a.jpg", b"text").contains("Use JPEG, PNG, WebP, GIF or SVG"));
        let photo = encode("a", &noise(60, 40), 60).unwrap().bytes;
        assert!(error("a.jpg", &photo[..300]).contains("cannot read the picture"));
        assert!(error("a.svg", b"text").contains("is not a valid SVG"));

        let folder = tempfile::tempdir().unwrap();
        let missing = || {
            open(&folder.path().join("a.jpg"), 80)
                .unwrap_err()
                .to_string()
        };
        assert!(missing().ends_with("a.jpg. Files in that folder: none"));
        fs::write(folder.path().join("c.png"), "").unwrap();
        fs::write(folder.path().join("b.png"), "").unwrap();
        assert!(missing().ends_with("a.jpg. Files in that folder: b.png, c.png"));
    }
}
