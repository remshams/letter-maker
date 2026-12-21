//! The letter as A4 pages. Typst is built in, so no browser is needed.
use anyhow::{Result, anyhow};
use typst_as_lib::TypstEngine;
use typst_layout::PagedDocument;
use unicode_normalization::char::is_combining_mark;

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

/// So many letters fit on a line, also in a heading beside a picture. Only wide capitals need more space.
const LONGEST: usize = 28;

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

/// Lets very long words continue on the next line. They would run off the page.
fn breakable(text: &str) -> String {
    let mut out = String::new();
    let mut length = 0;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let can_break = can_break(c, chars.peek());
        // An accent stays with its letter.
        if length >= LONGEST && !can_break && !is_combining_mark(c) {
            out.push('\u{200b}');
            length = 0;
        }
        out.push(c);
        length = if can_break { 0 } else { length + 1 };
    }
    out
}

/// True where Typst starts a new line on its own. It keeps numbers such as 12-34 together.
fn can_break(c: char, next: Option<&char>) -> bool {
    match c {
        '\u{a0}' => false,
        '/' | '-' => next.is_some_and(|next| next.is_alphabetic()),
        _ => c.is_whitespace(),
    }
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
                Inline::Text(text) => format!("#{};", string(&breakable(text))),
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
    let at_size = |size| {
        compile(
            source(letter, theme, blocks, pictures, file, size),
            pictures,
        )
    };
    let (document, pages, size) = fit(letter.max_pages, at_size)?;
    let bytes = typst_pdf::pdf(&document, &Default::default())
        .map_err(|error| anyhow!("cannot write the PDF: {error:?}"))?;
    Ok(Pdf { bytes, pages, size })
}

fn compile(source: String, pictures: &[Picture]) -> Result<(PagedDocument, usize)> {
    let engine = TypstEngine::builder()
        .main_file(source)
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

#[cfg(test)]
mod tests {
    use typst_library::layout::{Frame, FrameItem};

    use super::*;

    fn letter(layout: &str) -> Letter {
        serde_json::from_value(serde_json::json!({
            "subject": "Our \"party\"", "language": "de-AT", "outputs": [], "layout": layout
        }))
        .unwrap()
    }

    fn theme(font: &str) -> Theme {
        let slot = |alt: &str| serde_json::json!({"file": "a", "alt": alt});
        serde_json::from_value(serde_json::json!({
            "colors": {"page": "#000001", "paper": "#000002", "text": "#000003", "heading": "#000004"},
            "font": font,
            "images": {"top": slot("above"), "bottom": slot("below"), "side": slot("beside")}
        }))
        .unwrap()
    }

    fn picture(name: &str, width: u32, height: u32) -> Picture {
        let image = image::DynamicImage::new_rgb8(width, height);
        let image = crate::images::encode(&image, width).unwrap();
        Picture {
            name: name.into(),
            image,
        }
    }

    fn typst(markdown: &str, pictures: &[Picture]) -> String {
        let typst = Typst {
            pictures,
            file: &|file| (file == "a.png").then_some(0),
            column: 300.0,
        };
        typst.blocks(&text::parse(markdown))
    }

    #[test]
    fn writes_every_kind_of_block() {
        for (markdown, expected) in [
            ("## a", "#heading(level: 2)[#\"a\";]"),
            (
                "a\\\n**b** *c*",
                "#par[#\"a\";#linebreak();#strong[#\"b\";];#\" \";#emph[#\"c\";];]",
            ),
            (
                "- a\n- b",
                "#list([#par[#\"a\";]\n\n], [#par[#\"b\";]\n\n])",
            ),
            (
                "3. a\n4. b",
                "#enum(start: 3, [#par[#\"a\";]\n\n], [#par[#\"b\";]\n\n])",
            ),
            ("> a", "#pad(left: 6mm, emph[#par[#\"a\";]\n\n])"),
            (
                "***",
                "#align(center, line(length: 20mm, stroke: 0.6pt + ink))",
            ),
            (
                "[a](https://b.de)",
                "#par[#link(\"https://b.de\")[#underline[#\"a\";]];]",
            ),
            ("[a]()", "#par[#\"a\";]"),
            ("![](b.png)", "#par[]"),
        ] {
            assert_eq!(typst(markdown, &[]).trim_end(), expected);
        }
        assert_eq!(string("a \"b\" \\ c\nd"), r#""a \"b\" \\ c d""#);
    }

    #[test]
    fn gives_pictures_their_width() {
        let wide = [picture("p.png", 1000, 500)];
        let tall = [picture("p.png", 100, 1000)];
        for (markdown, pictures, width) in [
            ("![](a.png \"100\")", &wide, "75pt"),
            ("![](a.png)", &wide, "300pt"),
            ("![](a.png \"small\")", &wide, "105pt"),
            ("![](a.png \"full\")", &tall, "70pt"),
        ] {
            let expected = format!("#par[#box(image(\"p.png\", width: {width}, alt: \"\"));]\n\n");
            assert_eq!(typst(markdown, pictures), expected);
        }
        let centered = typst("![b](a.png \"100 centered\")", &wide);
        assert_eq!(
            centered,
            "#align(center)[#box(image(\"p.png\", width: 75pt, alt: \"b\"));]\n\n"
        );
        // Nothing is wider than in the email.
        let typst = Typst {
            pictures: &wide,
            file: &|_| Some(0),
            column: 1000.0,
        };
        assert!(
            typst
                .blocks(&text::parse("![](a.png)"))
                .contains("width: 402pt")
        );
    }

    fn page(layout: &str, pictures: &[Picture]) -> String {
        let blocks = text::parse("Hi\n\n![](a.png \"full\")");
        let last = pictures.len() - 1;
        source(
            &letter(layout),
            &theme("sans"),
            &blocks,
            pictures,
            &|_| Some(last),
            11.5,
        )
    }

    #[test]
    fn puts_pictures_above_and_below() {
        let around = [picture("top.png", 210, 40), picture("bottom.png", 210, 50)];
        let source = page("top-bottom", &around);
        for expected in [
            "#let ink = rgb(\"#000004\")",
            "#set document(title: \"Our \\\"party\\\"\")",
            "fill: rgb(\"#000002\"), margin: (left: 26mm, right: 26mm, top: 22mm, bottom: 22mm), background: none)",
            "#set text(font: \"Arimo\", size: 11.5pt, lang: \"de\", fill: rgb(\"#000003\"))",
            "#place(top + left, dx: -26mm, dy: -22mm, image(\"top.png\", width: 210mm, alt: \"above\"))\n#v(29mm)\n",
            "#v(1fr)\n#block(breakable: false, above: 8mm, height: 28mm, width: 100%, place(top + left, dx: -26mm, image(\"bottom.png\", width: 210mm, height: 50mm, alt: \"below\")))",
            // 158 mm are 447.87 points.
            "width: 447.87",
        ] {
            assert!(source.contains(expected), "{expected}\n{source}");
        }
        let flat = [picture("top.png", 210, 5), picture("bottom.png", 210, 5)];
        let source = page("top-bottom", &flat);
        assert!(source.contains("#v(0mm)") && source.contains("height: 1mm"));
        // The layout decides which pictures are used.
        assert!(!page("top", &around).contains("bottom.png\", width: 210mm"));
    }

    #[test]
    fn puts_a_picture_beside_the_text() {
        let source = page(
            "side",
            &[picture("side.png", 62, 297), picture("p.png", 900, 100)],
        );
        for expected in [
            "margin: (left: 78mm, right: 20mm,",
            "background: place(top + left, image(\"side.png\", width: 62mm, height: 100%, fit: \"cover\", alt: \"beside\"))",
            // 112 mm are 317.48 points.
            "width: 317.48",
        ] {
            assert!(source.contains(expected), "{expected}\n{source}");
        }
        assert!(!source.contains("#v("));
    }

    #[test]
    fn takes_the_largest_text_that_fits() {
        // Fits on one page at 10.5 points and on two at 12.
        let compile = |size: f64| -> Result<((), usize)> {
            Ok(((), 1 + usize::from(size > 10.5) + usize::from(size > 12.0)))
        };
        for (most, pages, size) in [(3, 3, 12.5), (2, 2, 12.0), (1, 1, 10.5), (0, 2, 11.0)] {
            assert_eq!(fit(most, compile).unwrap(), ((), pages, size));
        }
    }

    #[test]
    fn breaks_only_very_long_words() {
        let word = "a".repeat(28);
        for (text, expected) in [
            ("12-".repeat(10), "12-".repeat(9) + "1\u{200b}2-"),
            (
                "a\u{a0}".repeat(15),
                "a\u{a0}".repeat(14) + "\u{200b}a\u{a0}",
            ),
            ("_".repeat(30), "_".repeat(28) + "\u{200b}__"),
            (
                format!("{word} {word}/{word}-b"),
                format!("{word} {word}/{word}-b"),
            ),
            (
                format!("{word}{word}b"),
                format!("{word}\u{200b}{word}\u{200b}b"),
            ),
            (format!("{word}\u{301}b"), format!("{word}\u{301}\u{200b}b")),
        ] {
            assert_eq!(breakable(&text), expected);
        }
    }

    /// The text on a page in the order in which it is drawn
    fn drawn(frame: &Frame) -> String {
        frame
            .items()
            .map(|(_, item)| match item {
                FrameItem::Text(text) => text.text.to_string(),
                FrameItem::Group(group) => drawn(&group.frame),
                _ => String::new(),
            })
            .collect()
    }

    #[test]
    fn shows_every_word() {
        let markdown = "# Gr\u{fc}\u{df}e #1\n\na \\*b\\* #let x \"q\" \\\\ $c$ **d** *e* [f](g:h)\\\ni @j <k>\n\n> l ~ m -- n\n\n- o\n- p";
        let blocks = text::parse(markdown);
        let source = source(
            &letter("top"),
            &theme("serif"),
            &blocks,
            &[],
            &|_| None,
            12.0,
        );
        let (document, pages) = compile(source, &[]).unwrap();
        assert_eq!(pages, 1);
        let squeezed = |text: &str| {
            text.replace(char::is_whitespace, "")
                .replace('\u{2022}', "")
        };
        let shown = squeezed(&drawn(&document.pages()[0].frame));
        assert_eq!(shown, squeezed(&text::plain(&blocks, false)));
    }
}
