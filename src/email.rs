//! The letter as tables with inline styles, which is what classic Outlook understands, and as a mail draft.
use base64::{Engine, engine::general_purpose::STANDARD};

use crate::{
    config::{Font, Layout, Letter, Theme},
    images::Encoded,
    text::{self, Block, Inline, Width},
};

const WIDTH: u32 = 640;
const SIDE: u32 = 190;

/// A picture under the name that the HTML uses.
pub struct Picture {
    pub name: String,
    pub image: Encoded,
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// `pictures` holds the slots ("top.jpg") and the pictures in the text, which `file` maps from their path in the Markdown.
struct Html<'a> {
    theme: &'a Theme,
    pictures: &'a [Picture],
    file: &'a dyn Fn(&str) -> Option<usize>,
    space: u32,
}

impl Html<'_> {
    fn inlines(&self, inlines: &[Inline]) -> String {
        inlines
            .iter()
            .map(|inline| match inline {
                Inline::Text(text) => escape(text),
                Inline::Break => "<br>".into(),
                Inline::Strong(inner) => format!("<strong>{}</strong>", self.inlines(inner)),
                Inline::Emphasis(inner) => format!("<em>{}</em>", self.inlines(inner)),
                Inline::Link(url, inner) => format!("<a href=\"{}\" style=\"color:{};\">{}</a>", escape(url), self.theme.colors.heading, self.inlines(inner)),
                Inline::Image { file, alt, width, centered } => (self.file)(file).map_or(String::new(), |i| {
                    let Picture { name, image } = &self.pictures[i];
                    let width = match width.unwrap_or(Width::Pixels(image.width)) {
                        Width::Pixels(width) => width.min(self.space),
                        Width::Share(share) => (self.space as f64 * share).round() as u32,
                    };
                    let margin = if *centered { " margin:0 auto;" } else { "" };
                    format!("<img src=\"{name}\" width=\"{width}\" alt=\"{}\" style=\"display:block;{margin} width:{width}px; max-width:100%; height:auto; border:0;\">", escape(alt))
                }),
            })
            .collect()
    }

    fn blocks(&self, blocks: &[Block], gap: u32) -> String {
        let last = blocks.len().saturating_sub(1);
        blocks
            .iter()
            .enumerate()
            .map(|(i, block)| {
                let below = if i == last { 0 } else { gap };
                match block {
                    Block::Heading(level, inner) => {
                        let (size, line) = [(28, 36), (22, 30), (18, 26)][(*level as usize - 1).min(2)];
                        let level = (*level).min(3);
                        format!("<h{level} style=\"margin:0 0 {below}px; font-size:{size}px; line-height:{line}px; font-weight:normal; color:{};\">{}</h{level}>\n", self.theme.colors.heading, self.inlines(inner))
                    }
                    // Outlook ignores the margin of a picture, but not the alignment of the paragraph.
                    Block::Paragraph(inner) if text::centered(inner) => format!("<p align=\"center\" style=\"margin:0 0 {below}px; text-align:center;\">{}</p>\n", self.inlines(inner)),
                    Block::Paragraph(inner) => format!("<p style=\"margin:0 0 {below}px;\">{}</p>\n", self.inlines(inner)),
                    Block::List { start, items } => {
                        let items: String = items.iter().map(|item| format!("<li style=\"margin:0 0 4px;\">{}</li>\n", self.blocks(item, 4))).collect();
                        let (open, close) = match start {
                            Some(start) => (format!("ol start=\"{start}\""), "ol"),
                            None => ("ul".into(), "ul"),
                        };
                        format!("<{open} style=\"margin:0 0 {below}px; padding:0 0 0 26px;\">\n{items}</{close}>\n")
                    }
                    Block::Quote(inner) => format!("<div style=\"margin:0 0 {below}px 20px; font-style:italic;\">{}</div>\n", self.blocks(inner, gap)),
                    Block::Rule => format!("<p style=\"margin:0 0 {below}px; text-align:center; color:{};\">&#10042;</p>\n", self.theme.colors.heading),
                }
            })
            .collect()
    }
}

pub fn html(
    letter: &Letter,
    theme: &Theme,
    blocks: &[Block],
    pictures: &[Picture],
    file: &dyn Fn(&str) -> Option<usize>,
) -> String {
    let colors = &theme.colors;
    let side = letter.layout == Layout::Side;
    let padding = if side { 32 } else { 52 };
    let space = WIDTH - 2 * padding - if side { SIDE } else { 0 };
    let slot = |name: &str| {
        pictures.iter().find(|picture| {
            picture
                .name
                .rsplit_once('.')
                .is_some_and(|(stem, _)| stem == name)
        })
    };
    let alt = |name: &str| {
        theme
            .images
            .get(name)
            .map_or(String::new(), |slot| escape(&slot.alt))
    };
    let row = |name: &str| {
        slot(name).filter(|_| letter.layout.slots().contains(&name)).map_or(String::new(), |picture| {
            format!("<tr><td><img src=\"{}\" width=\"{WIDTH}\" alt=\"{}\" style=\"display:block; width:100%; max-width:{WIDTH}px; height:auto; border:0;\"></td></tr>\n", picture.name, alt(name))
        })
    };
    let family = match theme.font {
        Font::Serif => "Georgia,'Times New Roman',serif",
        Font::Sans => "Arial,Helvetica,sans-serif",
    };
    let body = Html {
        theme,
        pictures,
        file,
        space,
    }
    .blocks(blocks, 18);
    // Outlook can ignore a padding on a table cell, but not an empty cell.
    let gap = |width: u32| {
        format!(
            "<td class=\"gap\" width=\"{width}\" style=\"width:{width}px; font-size:1px;\">&nbsp;</td>"
        )
    };
    let column = slot("side").filter(|_| side).map_or(String::new(), |picture| {
        format!("<td class=\"side\" width=\"{SIDE}\" valign=\"top\" style=\"width:{SIDE}px;\"><img src=\"{}\" width=\"{SIDE}\" alt=\"{}\" style=\"display:block; width:{SIDE}px; height:auto; border:0;\"></td>", picture.name, alt("side"))
    });
    let line = |height: u32| {
        format!(
            "<tr><td height=\"{height}\" style=\"height:{height}px; font-size:1px; line-height:{height}px;\">&nbsp;</td></tr>"
        )
    };
    format!(
        r#"<!doctype html>
<html lang="{language}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light">
<title>{title}</title>
<style>
@media (max-width: 520px) {{ .gap {{ width: 24px !important; }} .side {{ display: none !important; }} }}
[data-ogsb] .page {{ background-color: {page} !important; }} [data-ogsb] .paper {{ background-color: {paper} !important; }} [data-ogsc] .text {{ color: {text} !important; }}
</style>
</head>
<body class="page" style="margin:0; padding:0; background-color:{page};">
<table role="presentation" class="page" width="100%" cellpadding="0" cellspacing="0" border="0" bgcolor="{page}"><tr><td align="center">
<table role="presentation" class="paper" width="{WIDTH}" cellpadding="0" cellspacing="0" border="0" bgcolor="{paper}" style="width:100%; max-width:{WIDTH}px; background-color:{paper};">
{top}<tr><td>
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0"><tr>{column}<td valign="top">
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0">{above}</table>
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0"><tr>{gap}<td class="text" valign="top" align="left" style="font-family:{family}; font-size:17px; line-height:27px; color:{text};">
{body}</td>{gap}</tr></table>
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0">{below}</table>
</td></tr></table>
</td></tr>
{bottom}</table>
</td></tr></table>
</body>
</html>
"#,
        language = escape(&letter.language),
        title = escape(&letter.subject),
        page = colors.page,
        paper = colors.paper,
        text = colors.text,
        top = row("top"),
        bottom = row("bottom"),
        above = line(30),
        below = line(36),
        gap = gap(padding),
    )
}

/// The HTML with the pictures inside, which opens in any browser.
pub fn standalone(html: &str, pictures: &[Picture]) -> String {
    pictures.iter().fold(html.to_string(), |html, picture| {
        html.replace(
            &format!("src=\"{}\"", picture.name),
            &format!(
                "src=\"data:{};base64,{}\"",
                picture.image.mime(),
                STANDARD.encode(&picture.image.bytes)
            ),
        )
    })
}

fn wrapped(bytes: &[u8]) -> String {
    let text = STANDARD.encode(bytes);
    text.as_bytes()
        .chunks(76)
        .map(|line| std::str::from_utf8(line).unwrap())
        .collect::<Vec<_>>()
        .join("\r\n")
}

/// Words with umlauts have to be encoded. Each piece may have at most 75 characters.
fn header(text: &str) -> String {
    if text.bytes().all(|byte| (0x20..0x7f).contains(&byte)) {
        return text.into();
    }
    let clean: Vec<char> = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    clean
        .chunks(10)
        .map(|part| {
            format!(
                "=?UTF-8?B?{}?=",
                STANDARD.encode(part.iter().collect::<String>())
            )
        })
        .collect::<Vec<_>>()
        .join("\r\n ")
}

/// A mail without sender and date. Outlook opens it as a draft because of `X-Unsent`.
pub fn draft(
    subject: &str,
    html: &str,
    plain: &str,
    pictures: &[Picture],
    pdf: Option<(&str, &[u8])>,
) -> String {
    let used: Vec<&Picture> = pictures
        .iter()
        .filter(|picture| html.contains(&format!("src=\"{}\"", picture.name)))
        .collect();
    let html = used.iter().fold(html.to_string(), |html, picture| {
        html.replace(
            &format!("src=\"{}\"", picture.name),
            &format!("src=\"cid:{}@letter-maker\"", picture.name),
        )
    });
    let part = |headers: &str, bytes: &[u8]| {
        format!(
            "{headers}\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n",
            wrapped(bytes)
        )
    };
    let multipart = |kind: &str, boundary: &str, parts: &[String]| {
        let parts: String = parts
            .iter()
            .map(|part| format!("--{boundary}\r\n{part}"))
            .collect();
        format!(
            "Content-Type: multipart/{kind}; boundary=\"{boundary}\"\r\n\r\n{parts}--{boundary}--\r\n"
        )
    };
    let mut related = vec![part(
        "Content-Type: text/html; charset=utf-8",
        html.as_bytes(),
    )];
    related.extend(used.iter().map(|Picture { name, image }| {
        part(&format!("Content-Type: {}; name=\"{name}\"\r\nContent-ID: <{name}@letter-maker>\r\nContent-Disposition: inline; filename=\"{name}\"", image.mime()), &image.bytes)
    }));
    let mut body = multipart(
        "alternative",
        "letter-maker-text",
        &[
            part(
                "Content-Type: text/plain; charset=utf-8",
                plain.replace('\n', "\r\n").as_bytes(),
            ),
            multipart(
                "related; type=\"text/html\"",
                "letter-maker-pictures",
                &related,
            ),
        ],
    );
    if let Some((name, bytes)) = pdf {
        body = multipart(
            "mixed",
            "letter-maker-files",
            &[
                body,
                part(
                    &format!(
                        "Content-Type: application/pdf; name=\"{name}\"\r\nContent-Disposition: attachment; filename=\"{name}\""
                    ),
                    bytes,
                ),
            ],
        );
    }
    format!(
        "X-Unsent: 1\r\nSubject: {}\r\nMIME-Version: 1.0\r\n{body}",
        header(subject)
    )
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn letter(layout: &str) -> Letter {
        serde_json::from_value(serde_json::json!({
            "subject": "Us & you", "language": "de", "outputs": [], "layout": layout
        }))
        .unwrap()
    }

    fn theme(font: &str) -> Theme {
        let slot = |alt: &str| serde_json::json!({"file": "a", "alt": alt});
        serde_json::from_value(serde_json::json!({
            "colors": {"page": "#000001", "paper": "#000002", "text": "#000003", "heading": "#000004"},
            "font": font,
            "images": {"top": slot("a \"b\""), "bottom": slot("below"), "side": slot("beside")}
        }))
        .unwrap()
    }

    fn picture(name: &str, width: u32) -> Picture {
        let image = image::DynamicImage::new_rgb8(width, 10);
        Picture {
            name: name.into(),
            image: crate::images::encode(&image, width).unwrap(),
        }
    }

    fn body(markdown: &str) -> String {
        let html = Html {
            theme: &theme("serif"),
            pictures: &[picture("p.png", 400)],
            file: &|file| (file == "a.png").then_some(0),
            space: 300,
        };
        html.blocks(&text::parse(markdown), 18)
    }

    #[test]
    fn writes_every_kind_of_block() {
        for (markdown, expected) in [
            (
                "a <b> & \"c\"\\\n**d** *e*\n\nf",
                "<p style=\"margin:0 0 18px;\">a &lt;b&gt; &amp; &quot;c&quot;<br><strong>d</strong> <em>e</em></p>\n<p style=\"margin:0 0 0px;\">f</p>\n",
            ),
            (
                "# a",
                "<h1 style=\"margin:0 0 0px; font-size:28px; line-height:36px; font-weight:normal; color:#000004;\">a</h1>\n",
            ),
            (
                "## a",
                "<h2 style=\"margin:0 0 0px; font-size:22px; line-height:30px; font-weight:normal; color:#000004;\">a</h2>\n",
            ),
            (
                "##### a",
                "<h3 style=\"margin:0 0 0px; font-size:18px; line-height:26px; font-weight:normal; color:#000004;\">a</h3>\n",
            ),
            (
                "- a",
                "<ul style=\"margin:0 0 0px; padding:0 0 0 26px;\">\n<li style=\"margin:0 0 4px;\"><p style=\"margin:0 0 0px;\">a</p>\n</li>\n</ul>\n",
            ),
            (
                "4. a",
                "<ol start=\"4\" style=\"margin:0 0 0px; padding:0 0 0 26px;\">\n<li style=\"margin:0 0 4px;\"><p style=\"margin:0 0 0px;\">a</p>\n</li>\n</ol>\n",
            ),
            (
                "> a",
                "<div style=\"margin:0 0 0px 20px; font-style:italic;\"><p style=\"margin:0 0 0px;\">a</p>\n</div>\n",
            ),
            (
                "***",
                "<p style=\"margin:0 0 0px; text-align:center; color:#000004;\">&#10042;</p>\n",
            ),
            (
                "[a](https://b.de?c&d)",
                "<p style=\"margin:0 0 0px;\"><a href=\"https://b.de?c&amp;d\" style=\"color:#000004;\">a</a></p>\n",
            ),
            ("![](b.png)", "<p style=\"margin:0 0 0px;\"></p>\n"),
        ] {
            assert_eq!(body(markdown), expected);
        }
    }

    #[test]
    fn gives_pictures_their_width() {
        for (title, width) in [("", 300), ("100", 100), ("small", 105), ("full", 300)] {
            let expected = format!(
                "<p style=\"margin:0 0 0px;\"><img src=\"p.png\" width=\"{width}\" alt=\"&lt;\" style=\"display:block; width:{width}px; max-width:100%; height:auto; border:0;\"></p>\n"
            );
            assert_eq!(body(&format!("![\\<](a.png \"{title}\")")), expected);
        }
        let centered = body("![](a.png \"100 centered\")");
        assert!(
            centered.starts_with(
                "<p align=\"center\" style=\"margin:0 0 0px; text-align:center;\"><img "
            )
        );
        assert!(centered.contains("display:block; margin:0 auto; width:100px;"));
    }

    fn page(layout: &str, font: &str) -> String {
        let pictures = [
            picture("top.png", 9),
            picture("bottom.png", 9),
            picture("side.png", 9),
            picture("picture-1.png", 900),
        ];
        let blocks = text::parse("![](a.png)");
        html(&letter(layout), &theme(font), &blocks, &pictures, &|_| {
            Some(3)
        })
    }

    #[test]
    fn puts_pictures_above_and_below() {
        let html = page("top-bottom", "serif");
        let row = |name: &str, alt: &str| {
            format!(
                "<tr><td><img src=\"{name}.png\" width=\"640\" alt=\"{alt}\" style=\"display:block; width:100%; max-width:640px; height:auto; border:0;\"></td></tr>\n"
            )
        };
        for expected in [
            row("top", "a &quot;b&quot;") + "<tr><td>\n",
            "</td></tr>\n".to_string() + &row("bottom", "below") + "</table>",
            "<html lang=\"de\">".into(),
            "<title>Us &amp; you</title>".into(),
            "bgcolor=\"#000001\"".into(),
            "bgcolor=\"#000002\"".into(),
            "font-family:Georgia,'Times New Roman',serif; font-size:17px; line-height:27px; color:#000003;".into(),
            "<td class=\"gap\" width=\"52\" style=\"width:52px;".into(),
            "<td height=\"30\" style=\"height:30px;".into(),
            "<td height=\"36\" style=\"height:36px;".into(),
            "src=\"picture-1.png\" width=\"536\"".into(),
        ] {
            assert!(html.contains(&expected), "{expected}\n{html}");
        }
        assert!(!html.contains("side.png"));
        assert!(!page("top", "serif").contains("bottom.png"));
    }

    #[test]
    fn puts_a_picture_beside_the_text() {
        let html = page("side", "sans");
        for expected in [
            "<tr><td class=\"side\" width=\"190\" valign=\"top\" style=\"width:190px;\"><img src=\"side.png\" width=\"190\" alt=\"beside\"",
            "font-family:Arial,Helvetica,sans-serif;",
            "<td class=\"gap\" width=\"32\"",
            "src=\"picture-1.png\" width=\"386\"",
        ] {
            assert!(html.contains(expected), "{expected}\n{html}");
        }
        assert!(!html.contains("top.png"));
    }

    #[test]
    fn keeps_the_lines_of_a_mail_short() {
        assert_eq!(header("Hi ~ you"), "Hi ~ you");
        assert_eq!(header("Gr\u{fc}\u{df}e"), "=?UTF-8?B?R3LDvMOfZQ==?=");
        assert_eq!(header("a\nb"), "=?UTF-8?B?YSBi?=");
        let lines = wrapped(&[0; 100]);
        let lines: Vec<usize> = lines.split("\r\n").map(str::len).collect();
        assert_eq!(lines, [76, 60]);
        // Pictures that the text does not use stay out.
        let mail = draft("Hi", "<p>", "a\nb", &[picture("p.png", 9)], None);
        assert!(!mail.contains("p.png"));
    }

    proptest! {
        #[test]
        fn a_subject_reads_back_unchanged(subject in "[ -~\u{e4}\u{1f384}]{0,60}\u{fc}") {
            let header = header(&subject);
            let mut read = Vec::new();
            for line in header.split("\r\n ") {
                prop_assert!(line.len() <= 75);
                let word = line.strip_prefix("=?UTF-8?B?").unwrap().strip_suffix("?=").unwrap();
                read.extend(STANDARD.decode(word).unwrap());
            }
            prop_assert_eq!(String::from_utf8(read).unwrap(), subject);
        }

        #[test]
        fn the_email_changes_no_word(markdown in "([ -~\u{e4}\n]|\n\n|# |- |1\\. |> |&lt;){0,25}") {
            let html = format!("<x>{}</x>", body(&markdown).replace("<br>", " ").replace("&#10042;", ""));
            // Pictures have no closing tag, and they hold no words of the text.
            prop_assume!(!html.contains("<img"));
            let tree = roxmltree::Document::parse(&html).unwrap();
            let shown: Vec<&str> = tree.descendants().filter(|node| node.is_text()).filter_map(|node| node.text()).collect();
            let plain = text::plain(&text::parse(&markdown), false);
            let squeezed = |text: &str| text.replace(char::is_whitespace, "");
            prop_assert_eq!(squeezed(&shown.concat()), squeezed(&plain));
        }
    }
}
