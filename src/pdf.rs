//! The letter as A4 pages. Typst is built in, so no browser is needed.
use anyhow::{Result, anyhow};
use typst_as_lib::TypstEngine;
use typst_layout::PagedDocument;

use crate::{
    config::{Font, Layout, Letter, Theme},
    email::Picture,
    text::{self, Block, Inline, Width},
};

pub static FONTS: [&[u8]; 8] = [
    include_bytes!("../fonts/Gelasio-Regular.ttf"),
    include_bytes!("../fonts/Gelasio-Bold.ttf"),
    include_bytes!("../fonts/Gelasio-Italic.ttf"),
    include_bytes!("../fonts/Gelasio-BoldItalic.ttf"),
    include_bytes!("../fonts/Arimo-Regular.ttf"),
    include_bytes!("../fonts/Arimo-Bold.ttf"),
    include_bytes!("../fonts/Arimo-Italic.ttf"),
    include_bytes!("../fonts/Arimo-BoldItalic.ttf"),
];

/// The text sizes to try until the letter fits, in points
const SIZES: [f64; 7] = [12.5, 12.0, 11.5, 11.0, 10.5, 10.0, 9.5];
/// Small text is only worth it when it saves the page.
const NORMAL: f64 = 11.0;
/// The tallest picture that fits on a page, in points
const TALLEST: f64 = 700.0;

pub struct Pdf {
    pub bytes: Vec<u8>,
    pub pages: usize,
    pub size: f64,
}

/// Text as a Typst string, so that nothing in it is read as code.
fn string(text: &str) -> String {
    format!(
        "\"{}\"",
        text.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', " ")
    )
}

struct Typst<'a> {
    pictures: &'a [Picture],
    file: &'a dyn Fn(&str) -> Option<usize>,
    /// The text width in points
    column: f64,
}

impl Typst<'_> {
    fn inlines(&self, inlines: &[Inline]) -> String {
        inlines
            .iter()
            .map(|inline| match inline {
                Inline::Text(text) => format!("#{};", string(text)),
                Inline::Break => "#linebreak();".into(),
                Inline::Strong(inner) => format!("#strong[{}];", self.inlines(inner)),
                Inline::Emphasis(inner) => format!("#emph[{}];", self.inlines(inner)),
                Inline::Link(url, inner) if !url.is_empty() => format!(
                    "#link({})[#underline[{}]];",
                    string(url),
                    self.inlines(inner)
                ),
                Inline::Link(_, inner) => self.inlines(inner),
                Inline::Image {
                    file, alt, width, ..
                } => (self.file)(file).map_or(String::new(), |i| {
                    let Picture { name, image } = &self.pictures[i];
                    // An email pixel is 0.75 points.
                    let width = match width.unwrap_or(Width::Pixels(image.width)) {
                        Width::Pixels(width) => (width.min(536) as f64 * 0.75).min(self.column),
                        Width::Share(share) => self.column * share,
                    };
                    let width = width.min(TALLEST * image.width as f64 / image.height as f64);
                    format!(
                        "#box(image({}, width: {width}pt, alt: {}));",
                        string(name),
                        string(alt)
                    )
                }),
            })
            .collect()
    }

    fn blocks(&self, blocks: &[Block]) -> String {
        blocks
            .iter()
            .map(|block| match block {
                Block::Heading(level, inner) => {
                    format!("#heading(level: {level})[{}]\n\n", self.inlines(inner))
                }
                Block::Paragraph(inner) if text::centered(inner) => {
                    format!("#align(center)[{}]\n\n", self.inlines(inner))
                }
                Block::Paragraph(inner) => format!("#par[{}]\n\n", self.inlines(inner)),
                Block::List { start, items } => {
                    let items: Vec<String> = items
                        .iter()
                        .map(|item| format!("[{}]", self.blocks(item)))
                        .collect();
                    match start {
                        Some(start) => format!("#enum(start: {start}, {})\n\n", items.join(", ")),
                        None => format!("#list({})\n\n", items.join(", ")),
                    }
                }
                Block::Quote(inner) => format!("#pad(left: 6mm, emph[{}])\n\n", self.blocks(inner)),
                Block::Rule => "#align(center, line(length: 20mm, stroke: 0.6pt + ink))\n\n".into(),
            })
            .collect()
    }
}

fn source(
    letter: &Letter,
    theme: &Theme,
    blocks: &[Block],
    pictures: &[Picture],
    file: &dyn Fn(&str) -> Option<usize>,
    size: f64,
) -> String {
    let slot = |name: &str| {
        pictures.iter().find(|picture| {
            letter.layout.slots().contains(&name) && picture.name.starts_with(&format!("{name}."))
        })
    };
    let alt = |name: &str| string(theme.images.get(name).map_or("", |slot| &slot.alt));
    let height =
        |picture: &Picture| 210.0 * picture.image.height as f64 / picture.image.width as f64;
    let side = letter.layout == Layout::Side;
    let (left, right) = if side { (78, 20) } else { (26, 26) };
    let background = slot("side").map_or("none".into(), |picture| {
        format!(
            "place(top + left, image({}, width: 62mm, height: 100%, fit: \"cover\", alt: {}))",
            string(&picture.name),
            alt("side")
        )
    });
    let top = slot("top").map_or(String::new(), |picture| {
        let height = height(picture);
        format!("#place(top + left, dx: -{left}mm, dy: -22mm, image({}, width: 210mm, alt: {}))\n#v({}mm)\n", string(&picture.name), alt("top"), (height - 22.0 + 11.0).max(0.0))
    });
    // The last picture stands at the lower edge of the last page.
    let bottom = slot("bottom").map_or(String::new(), |picture| {
        format!("#v(1fr)\n#block(breakable: false, above: 8mm, height: {}mm, width: 100%, place(top + left, dx: -{left}mm, image({}, width: 210mm, height: {}mm, alt: {})))\n", (height(picture) - 22.0).max(1.0), string(&picture.name), height(picture), alt("bottom"))
    });
    let font = match theme.font {
        Font::Serif => "Gelasio",
        Font::Sans => "Arimo",
    };
    format!(
        r#"#let ink = rgb("{heading}")
#set document(title: {title})
#set page(paper: "a4", fill: rgb("{paper}"), margin: (left: {left}mm, right: {right}mm, top: 22mm, bottom: 22mm), background: {background})
#set text(font: "{font}", size: {size}pt, lang: {language}, fill: rgb("{text}"))
#set par(leading: 0.72em, spacing: 1.25em)
#show heading: set text(fill: ink, weight: "regular")
#show heading: set block(below: 1.1em)
#show heading.where(level: 1): set text(size: 1.25em)
{top}{body}{bottom}"#,
        heading = theme.colors.heading,
        paper = theme.colors.paper,
        text = theme.colors.text,
        title = string(&letter.subject),
        language = string(letter.language.get(..2).unwrap_or("en")),
        body = Typst {
            pictures,
            file,
            column: (210 - left - right) as f64 / 25.4 * 72.0
        }
        .blocks(blocks),
    )
}

pub fn make(
    letter: &Letter,
    theme: &Theme,
    blocks: &[Block],
    pictures: &[Picture],
    file: &dyn Fn(&str) -> Option<usize>,
) -> Result<Pdf> {
    let compile = |size: f64| -> Result<(PagedDocument, usize)> {
        let engine = TypstEngine::builder()
            .main_file(source(letter, theme, blocks, pictures, file, size))
            .fonts(FONTS)
            .with_static_file_resolver(
                pictures
                    .iter()
                    .map(|picture| (picture.name.as_str(), picture.image.bytes.clone())),
            )
            .build();
        let document: PagedDocument = engine
            .compile()
            .output
            .map_err(|error| anyhow!("cannot make the PDF: {error}"))?;
        let pages = document.pages().len();
        Ok((document, pages))
    };
    let (document, pages, size) = fit(letter.max_pages, compile)?;
    let bytes = typst_pdf::pdf(&document, &Default::default())
        .map_err(|error| anyhow!("cannot write the PDF: {error:?}"))?;
    Ok(Pdf { bytes, pages, size })
}

/// Compiles with the largest text that needs at most `most` pages.
fn fit<T>(most: usize, compile: impl Fn(f64) -> Result<(T, usize)>) -> Result<(T, usize, f64)> {
    for size in SIZES {
        let (document, pages) = compile(size)?;
        if pages <= most {
            return Ok((document, pages, size));
        }
    }
    let (document, pages) = compile(NORMAL)?;
    Ok((document, pages, NORMAL))
}
