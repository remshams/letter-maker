//! Reads the text and the pictures of a Word file. The look of the document is left behind.
use std::{
    collections::HashMap,
    fs::File,
    io::{Cursor, Read},
    path::Path,
};

use anyhow::{Context, Result, anyhow};
use roxmltree::{Document, Node};
use zip::ZipArchive;

use crate::text;

pub struct Docx {
    pub markdown: String,
    /// The words of the document, taken from the file itself and not from the Markdown
    pub plain: String,
    pub images: Vec<(String, Vec<u8>)>,
    pub warnings: Vec<String>,
}

type Archive = ZipArchive<Cursor<Vec<u8>>>;

fn part(archive: &mut Archive, name: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    archive.by_name(name).ok()?.read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

fn xml(archive: &mut Archive, name: &str) -> Option<String> {
    String::from_utf8(part(archive, name)?)
        .ok()
        .map(|text| text.trim_start_matches('\u{feff}').to_string())
}

fn attr<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|attribute| attribute.name() == name)
        .map(|attribute| attribute.value())
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|child| child.has_tag_name_local(name))
}

trait Local {
    fn has_tag_name_local(&self, name: &str) -> bool;
}

impl Local for Node<'_, '_> {
    fn has_tag_name_local(&self, name: &str) -> bool {
        self.is_element() && self.tag_name().name() == name
    }
}

/// `<w:b/>` turns bold on and `<w:b w:val="0"/>` turns it off.
fn on(properties: Option<Node>, name: &str) -> bool {
    properties
        .and_then(|node| child(node, name))
        .is_some_and(|node| !matches!(attr(node, "val"), Some("0" | "false" | "off")))
}

#[derive(Clone, Default, PartialEq)]
struct Look {
    bold: bool,
    italic: bool,
    link: Option<String>,
}

enum Piece {
    Text(String, Look),
    /// Its name and its look as a Markdown title
    Image(String, String),
}

struct Reader<'n> {
    /// The pictures that the user supplied
    names: &'n [String],
    targets: HashMap<String, String>,
    /// Style id to its English name. Word translates the ids, but not the names.
    styles: HashMap<String, String>,
    bullets: HashMap<(String, String), bool>,
    images: Vec<String>,
    warnings: Vec<String>,
    markdown: Vec<String>,
    plain: Vec<String>,
    in_list: bool,
}

pub fn read(path: &Path, names: &[String]) -> Result<Docx> {
    let mut bytes = Vec::new();
    File::open(path)?.read_to_end(&mut bytes)?;
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|_| {
        anyhow!(
            "{} is not a Word file. Save it as .docx again.",
            path.display()
        )
    })?;
    let document = xml(&mut archive, "word/document.xml").context("the Word file has no text")?;
    let tree = Document::parse(&document)?;

    let mut warnings = Vec::new();
    for (name, what) in [
        ("word/footnotes.xml", "footnotes"),
        ("word/header1.xml", "a page header"),
        ("word/footer1.xml", "a page footer"),
    ] {
        let has_text = xml(&mut archive, name).is_some_and(|text| {
            Document::parse(&text).is_ok_and(|tree| {
                tree.descendants().any(|node| {
                    node.has_tag_name_local("t") && !node.text().unwrap_or("").trim().is_empty()
                })
            })
        });
        if has_text {
            warnings.push(format!("the document has {what}, which was not imported"));
        }
    }

    let mut reader = Reader {
        names,
        targets: relations(&mut archive),
        styles: styles(&mut archive),
        bullets: bullets(&mut archive),
        images: Vec::new(),
        warnings,
        markdown: Vec::new(),
        plain: Vec::new(),
        in_list: false,
    };
    let body = tree
        .descendants()
        .find(|node| node.has_tag_name_local("body"))
        .context("the Word file has no text")?;
    reader.blocks(body);

    let mut images = Vec::new();
    for target in &reader.images {
        let name = target.rsplit('/').next().unwrap_or(target).to_string();
        let inside = if target.starts_with('/') {
            target.trim_start_matches('/').to_string()
        } else {
            format!("word/{target}")
        };
        match part(&mut archive, &inside) {
            Some(bytes) if !images.iter().any(|(known, _)| *known == name) => {
                images.push((name, bytes))
            }
            Some(_) => {}
            None => reader
                .warnings
                .push(format!("the picture {name} is not inside the Word file")),
        }
    }
    let markdown = reader.markdown.concat().trim().to_string() + "\n";
    Ok(Docx {
        markdown,
        plain: reader.plain.join("\n\n"),
        images,
        warnings: reader.warnings,
    })
}

fn relations(archive: &mut Archive) -> HashMap<String, String> {
    let Some(text) = xml(archive, "word/_rels/document.xml.rels") else {
        return HashMap::new();
    };
    let Ok(tree) = Document::parse(&text) else {
        return HashMap::new();
    };
    tree.descendants()
        .filter_map(|node| {
            Some((
                attr(node, "Id")?.to_string(),
                attr(node, "Target")?.to_string(),
            ))
        })
        .collect()
}

fn styles(archive: &mut Archive) -> HashMap<String, String> {
    let Some(text) = xml(archive, "word/styles.xml") else {
        return HashMap::new();
    };
    let Ok(tree) = Document::parse(&text) else {
        return HashMap::new();
    };
    tree.descendants()
        .filter(|node| node.has_tag_name_local("style"))
        .filter_map(|node| {
            Some((
                attr(node, "styleId")?.to_string(),
                attr(child(node, "name")?, "val")?.to_lowercase(),
            ))
        })
        .collect()
}

/// Says for each list and level if it has bullets instead of numbers.
fn bullets(archive: &mut Archive) -> HashMap<(String, String), bool> {
    let mut out = HashMap::new();
    let Some(text) = xml(archive, "word/numbering.xml") else {
        return out;
    };
    let Ok(tree) = Document::parse(&text) else {
        return out;
    };
    for list in tree
        .descendants()
        .filter(|node| node.has_tag_name_local("num"))
    {
        let Some(kind) = child(list, "abstractNumId").and_then(|node| attr(node, "val")) else {
            continue;
        };
        let Some(definition) = tree.descendants().find(|node| {
            node.has_tag_name_local("abstractNum") && attr(*node, "abstractNumId") == Some(kind)
        }) else {
            continue;
        };
        for level in definition
            .children()
            .filter(|node| node.has_tag_name_local("lvl"))
        {
            let format = child(level, "numFmt")
                .and_then(|node| attr(node, "val"))
                .unwrap_or("bullet");
            if let (Some(id), Some(depth)) = (attr(list, "numId"), attr(level, "ilvl")) {
                out.insert(
                    (id.to_string(), depth.to_string()),
                    matches!(format, "bullet" | "none"),
                );
            }
        }
    }
    out
}

impl Reader<'_> {
    fn blocks(&mut self, parent: Node) {
        for node in parent.children().filter(Node::is_element) {
            match node.tag_name().name() {
                "p" => self.paragraph(node),
                "tbl" => {
                    self.warnings
                        .push("a table was imported as single paragraphs".into());
                    for cell in node
                        .descendants()
                        .filter(|node| node.has_tag_name_local("tc"))
                    {
                        // A table inside a cell is reached by the cell's own blocks.
                        if cell
                            .ancestors()
                            .filter(|node| node.has_tag_name_local("tbl"))
                            .nth(0)
                            == Some(node)
                        {
                            self.blocks(cell);
                        }
                    }
                }
                "sdt" | "sdtContent" | "ins" | "moveTo" | "customXml" => self.blocks(node),
                _ => {}
            }
        }
    }

    fn paragraph(&mut self, node: Node) {
        let properties = child(node, "pPr");
        let style = properties
            .and_then(|node| child(node, "pStyle"))
            .and_then(|node| attr(node, "val"))
            .unwrap_or("");
        let style = self
            .styles
            .get(style)
            .cloned()
            .unwrap_or_else(|| style.to_lowercase());

        let mut pieces = Vec::new();
        let mut boxes = Vec::new();
        self.runs(node, &Look::default(), &mut pieces, &mut boxes);

        let centered = properties
            .and_then(|node| child(node, "jc"))
            .and_then(|node| attr(node, "val"))
            == Some("center");
        if centered && plain(&pieces).trim().is_empty() {
            for piece in &mut pieces {
                if let Piece::Image(_, title) = piece {
                    *title = format!("{title} centered").trim_start().into();
                }
            }
        }
        let level = match style.as_str() {
            "title" => Some(1),
            _ => style
                .strip_prefix("heading ")
                .and_then(|level| level.parse::<usize>().ok())
                .map(|level| level.min(3)),
        };
        let list = properties
            .and_then(|node| child(node, "numPr"))
            .and_then(|node| {
                let id = attr(child(node, "numId")?, "val")?.to_string();
                let depth = child(node, "ilvl")
                    .and_then(|node| attr(node, "val"))
                    .unwrap_or("0")
                    .to_string();
                (id != "0").then_some((id, depth))
            });
        let list = list
            .or_else(|| {
                style
                    .starts_with("list bullet")
                    .then(|| ("bullet".into(), "0".into()))
            })
            .or_else(|| {
                style
                    .starts_with("list number")
                    .then(|| ("number".into(), "0".into()))
            });

        for pieces in split_notes(pieces) {
            self.part(&pieces, level, list.clone());
        }
        for content in boxes {
            self.blocks(content);
        }
    }

    /// A paragraph, or the part of it before or after a picture note, or the note
    fn part(&mut self, pieces: &[Piece], level: Option<usize>, list: Option<(String, String)>) {
        let plain = plain(pieces);
        if !has_image(pieces)
            && let Some(picture) = text::note_picture(&plain, self.names, &mut self.warnings)
        {
            self.markdown.push(format!("\n\n{picture}"));
            self.in_list = false;
            return;
        }
        if !plain.trim().is_empty() {
            self.plain.push(plain.clone());
        }
        let mut markdown = markdown(pieces);
        // Some formatting cannot be written in Markdown, for example bold that ends in the middle of a word after a dot.
        let read_back = text::plain(&text::parse(&markdown), false);
        if words(&read_back) != words(&plain) {
            markdown = markdown_plain(pieces);
            self.warnings.push(format!(
                "bold and italics were left out in \"{}\"",
                plain.trim().chars().take(40).collect::<String>()
            ));
        }
        if !markdown.trim().is_empty() {
            match (level, list) {
                (Some(level), _) => {
                    let title = markdown_plain(pieces).replace("\\\n", " ");
                    self.markdown
                        .push(format!("\n\n{}", text::heading(level, title.trim())));
                    self.in_list = false;
                }
                (None, Some((id, depth))) => {
                    let bullet = self
                        .bullets
                        .get(&(id.clone(), depth.clone()))
                        .copied()
                        .unwrap_or(id != "number");
                    let indent = "   ".repeat(depth.parse().unwrap_or(0));
                    let gap = if self.in_list { "\n" } else { "\n\n" };
                    let marker = if bullet { "-  " } else { "1. " };
                    self.markdown.push(format!(
                        "{gap}{indent}{marker}{}",
                        markdown.trim().replace('\n', &format!("\n{indent}   "))
                    ));
                    self.in_list = true;
                }
                (None, None) => {
                    self.markdown.push(format!("\n\n{}", markdown.trim()));
                    self.in_list = false;
                }
            }
        }
    }

    fn runs<'a, 'i>(
        &mut self,
        parent: Node<'a, 'i>,
        look: &Look,
        pieces: &mut Vec<Piece>,
        boxes: &mut Vec<Node<'a, 'i>>,
    ) {
        for node in parent.children().filter(Node::is_element) {
            match node.tag_name().name() {
                "r" => {
                    let properties = child(node, "rPr");
                    if on(properties, "vanish") {
                        continue;
                    }
                    let look = Look {
                        bold: on(properties, "b"),
                        italic: on(properties, "i"),
                        link: look.link.clone(),
                    };
                    self.runs(node, &look, pieces, boxes);
                }
                "hyperlink" => {
                    let link = attr(node, "id")
                        .and_then(|id| self.targets.get(id))
                        .cloned();
                    self.runs(
                        node,
                        &Look {
                            link,
                            ..look.clone()
                        },
                        pieces,
                        boxes,
                    );
                }
                "t" => push(pieces, node.text().unwrap_or(""), look),
                "tab" => push(pieces, " ", look),
                "br" | "cr" if attr(node, "type").is_none_or(|kind| kind == "textWrapping") => {
                    push(pieces, "\n", look)
                }
                "noBreakHyphen" => push(pieces, "\u{2011}", look),
                "txbxContent" => boxes.push(node),
                "blip" | "imagedata" => {
                    if let Some(target) = attr(node, "embed")
                        .or(attr(node, "id"))
                        .and_then(|id| self.targets.get(id))
                        .cloned()
                    {
                        pieces.push(Piece::Image(
                            target.rsplit('/').next().unwrap_or(&target).to_string(),
                            size(node),
                        ));
                        self.images.push(target);
                    }
                }
                // Deleted text, formatting and the older copy of the same drawing
                "del" | "moveFrom" | "pPr" | "rPr" | "Fallback" | "instrText" => {}
                _ => self.runs(node, look, pieces, boxes),
            }
        }
    }
}

/// The width that a picture has in Word, as a Markdown title
fn size(blip: Node) -> String {
    let Some(frame) = blip
        .ancestors()
        .find(|node| node.has_tag_name_local("inline") || node.has_tag_name_local("anchor"))
    else {
        return String::new();
    };
    // A group has only one size for all of its pictures.
    if frame
        .descendants()
        .filter(|node| node.has_tag_name_local("blip"))
        .count()
        > 1
    {
        return String::new();
    }
    let width = child(frame, "extent")
        .and_then(|node| attr(node, "cx"))
        .and_then(|width| width.parse::<f64>().ok());
    // Word counts 12700 units per point, and an email pixel is 0.75 points.
    match width.map(|width| (width / 9525.0).round() as u32) {
        None | Some(0) => String::new(),
        Some(width) if width >= 536 => "full".into(),
        Some(width) => width.to_string(),
    }
}

fn plain(pieces: &[Piece]) -> String {
    pieces
        .iter()
        .map(|piece| {
            if let Piece::Text(text, _) = piece {
                text.as_str()
            } else {
                ""
            }
        })
        .collect()
}

fn has_image(pieces: &[Piece]) -> bool {
    pieces.iter().any(|piece| matches!(piece, Piece::Image(..)))
}

/// Gives each picture note its own part, because it can stand between two line breaks of one paragraph.
fn split_notes(pieces: Vec<Piece>) -> Vec<Vec<Piece>> {
    if !plain(&pieces).lines().any(text::is_note) {
        return vec![pieces];
    }
    let mut lines = vec![Vec::new()];
    for piece in pieces {
        match piece {
            Piece::Text(text, look) => {
                for (i, line) in text.split('\n').enumerate() {
                    if i > 0 {
                        lines.push(Vec::new());
                    }
                    push(lines.last_mut().unwrap(), line, &look);
                }
            }
            image => lines.last_mut().unwrap().push(image),
        }
    }
    let mut parts = vec![Vec::new()];
    for line in lines {
        if text::is_note(&plain(&line)) && !has_image(&line) {
            parts.extend([line, Vec::new()]);
            continue;
        }
        let part = parts.last_mut().unwrap();
        if !part.is_empty() {
            push(part, "\n", &Look::default());
        }
        for piece in line {
            match piece {
                Piece::Text(text, look) => push(part, &text, &look),
                image => part.push(image),
            }
        }
    }
    parts
}

fn push(pieces: &mut Vec<Piece>, text: &str, look: &Look) {
    match pieces.last_mut() {
        Some(Piece::Text(last, last_look)) if last_look == look => last.push_str(text),
        _ => pieces.push(Piece::Text(text.to_string(), look.clone())),
    }
}

pub fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(String::from).collect()
}

fn escaped(text: &str) -> String {
    text::escape(text).replace('\n', "\\\n")
}

fn image(name: &str, title: &str) -> String {
    text::picture(&format!("images/{name}"), "", title)
}

fn markdown_plain(pieces: &[Piece]) -> String {
    let mut text = String::new();
    let mut out = String::new();
    for piece in pieces {
        match piece {
            Piece::Text(part, _) => text += part,
            Piece::Image(name, title) => {
                out += &escaped(&std::mem::take(&mut text));
                out += &image(name, title);
            }
        }
    }
    out + &escaped(text.trim())
}

fn markdown(pieces: &[Piece]) -> String {
    let mut out = String::new();
    for piece in pieces {
        let (text, look) = match piece {
            Piece::Text(text, look) => (text, look),
            Piece::Image(name, title) => {
                out += &image(name, title);
                continue;
            }
        };
        // Spaces have to stand outside of the stars.
        let inner = text.trim();
        if inner.is_empty() {
            out += &text.replace('\n', "\\\n");
            continue;
        }
        let start = text.len() - text.trim_start().len();
        let end = start + inner.len();
        let marks = match (look.bold, look.italic) {
            (true, true) => "***",
            (true, false) => "**",
            (false, true) => "*",
            _ => "",
        };
        // Only the start of a line needs the escape for lists and headings.
        let safe = if out.is_empty() || out.ends_with('\n') {
            escaped(inner)
        } else {
            escaped(&format!("x{inner}"))[1..].to_string()
        };
        let mut part = format!("{marks}{safe}{marks}");
        if let Some(link) = &look.link {
            part = format!("[{part}](<{link}>)");
        }
        out += &text[..start].replace('\n', "\\\n");
        out += &part;
        out += &text[end..].replace('\n', "\\\n");
    }
    // A line break at the end of a paragraph would stay as a backslash.
    let mut out = out.trim();
    while let Some(rest) = out.strip_suffix('\\').filter(|rest| !rest.ends_with('\\')) {
        out = rest.trim_end();
    }
    out.to_string()
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use proptest::prelude::*;

    use super::*;

    const NAMES: &str =
        r#"xmlns:w="w" xmlns:r="r" xmlns:wp="wp" xmlns:a="a" xmlns:v="v" xmlns:mc="mc""#;

    /// A Word file with these parts. `body` goes into word/document.xml.
    fn file(body: &str, parts: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let body = format!("<w:body>{body}</w:body>");
        for (name, content) in [("word/document.xml", body.as_str())].iter().chain(parts) {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            if name.contains("media") {
                write!(zip, "{content}").unwrap();
            } else {
                write!(zip, "<w:root {NAMES}>{content}</w:root>").unwrap();
            }
        }
        zip.finish().unwrap().into_inner()
    }

    fn document_with(body: &str, parts: &[(&str, &str)]) -> Docx {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.docx");
        std::fs::write(&path, file(body, parts)).unwrap();
        read(&path, &["cookies.jpg".into()]).unwrap()
    }

    fn document(body: &str) -> Docx {
        document_with(body, &[])
    }

    fn paragraph(text: &str) -> String {
        format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
    }

    /// A paragraph with these properties
    fn with(properties: &str, content: &str) -> String {
        format!("<w:p><w:pPr>{properties}</w:pPr>{content}</w:p>")
    }

    fn run(properties: &str, text: &str) -> String {
        format!("<w:r><w:rPr>{properties}</w:rPr><w:t>{text}</w:t></w:r>")
    }

    /// A picture that is `width` email pixels wide in Word
    fn drawing(id: &str, width: f64) -> String {
        format!(
            r#"<w:r><w:drawing><wp:inline><wp:extent cx="{}"/><a:blip r:embed="{id}"/></wp:inline></w:drawing></w:r>"#,
            width * 9525.0
        )
    }

    const PICTURES: [(&str, &str); 3] = [
        (
            "word/_rels/document.xml.rels",
            r#"<a Id="p1" Target="media/one.png"/><a Id="p2" Target="/word/media/two.png"/><a Id="p3" Target="media/gone.png"/><a Id="web" Target="https://a.de"/>"#,
        ),
        ("word/media/one.png", "1"),
        ("word/media/two.png", "2"),
    ];

    #[test]
    fn keeps_spaces_outside_of_bold() {
        let read = document(
            "<w:p><w:r><w:t>und </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>jetzt </w:t></w:r><w:r><w:t>los</w:t></w:r></w:p>",
        );
        assert_eq!(read.markdown, "und **jetzt** los\n");
    }

    #[test]
    fn leaves_out_bold_that_markdown_cannot_show() {
        let read = document(
            "<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Wo:</w:t></w:r><w:r><w:t>hier</w:t></w:r></w:p>",
        );
        assert_eq!(read.markdown, "Wo:hier\n");
        assert_eq!(read.warnings.len(), 1);
    }

    #[test]
    fn replaces_a_note_inside_a_paragraph() {
        let read = document(
            "<w:p><w:r><w:t>one</w:t><w:br/><w:t>[Bild: coo</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>kies]</w:t><w:br/><w:t>two</w:t></w:r></w:p>",
        );
        assert_eq!(
            read.markdown,
            "one\n\n![](images/cookies.jpg \"medium centered\")\n\n**two**\n"
        );
        assert_eq!(read.plain, "one\n\ntwo");
        assert!(read.warnings.is_empty());
    }

    #[test]
    fn leaves_out_deleted_text() {
        let read = document(
            "<w:p><w:del><w:r><w:delText>alt</w:delText></w:r></w:del><w:ins><w:r><w:t>neu</w:t></w:r></w:ins></w:p>",
        );
        assert_eq!(read.plain, "neu");
    }

    #[test]
    fn reads_formatting_and_links() {
        let read = document_with(
            &format!(
                "<w:p>{}{}{}{}<w:hyperlink r:id=\"web\">{}</w:hyperlink></w:p>",
                run("<w:b/><w:i/>", "both"),
                run("<w:b w:val=\"0\"/>", " none "),
                run("<w:i/>", "italic"),
                run("<w:vanish/>", "hidden"),
                run("<w:b/>", " site")
            ),
            &PICTURES,
        );
        assert_eq!(
            read.markdown,
            "***both*** none *italic* [**site**](<https://a.de>)\n"
        );
        assert_eq!(read.plain, "both none italic site");
        assert!(read.warnings.is_empty());
    }

    #[test]
    fn joins_runs_with_the_same_look() {
        let read = document(&format!(
            "<w:p>{}{}</w:p>",
            run("<w:b/>", "to"),
            run("<w:b/>", "gether")
        ));
        assert_eq!(read.markdown, "**together**\n");
    }

    #[test]
    fn reads_special_characters() {
        let read = document(
            r#"<w:p><w:r><w:t>a</w:t><w:tab/><w:t>b</w:t><w:noBreakHyphen/><w:t>c</w:t><w:br w:type="page"/><w:br w:type="textWrapping"/><w:t>1. d</w:t><w:cr/></w:r></w:p>"#,
        );
        assert_eq!(read.markdown, "a b\u{2011}c\\\n1\\. d\n");
    }

    #[test]
    fn leaves_out_what_is_not_text() {
        let read = document(
            "<w:p><w:r><w:instrText><w:t>x</w:t></w:instrText><w:t>a</w:t></w:r><w:del><w:r><w:t>x</w:t></w:r></w:del><mc:Fallback><w:r><w:t>x</w:t></w:r></mc:Fallback></w:p><w:sectPr><w:p><w:r><w:t>x</w:t></w:r></w:p></w:sectPr>",
        );
        assert_eq!(read.plain, "a");
    }

    #[test]
    fn reads_headings_with_translated_styles() {
        let styles = r#"<w:style w:styleId="berschrift5"><w:name w:val="heading 5"/></w:style><w:style w:styleId="Titel"><w:name w:val="Title"/></w:style><w:other w:styleId="Text"><w:name w:val="heading 1"/></w:other>"#;
        let body = [
            with(
                r#"<w:pStyle w:val="Titel"/>"#,
                "<w:r><w:t>one</w:t><w:br/><w:t>1. two</w:t></w:r>",
            ),
            with(
                r#"<w:pStyle w:val="berschrift5"/>"#,
                &run("<w:b/>", "three"),
            ),
            with(r#"<w:pStyle w:val="Text"/>"#, &run("", "four")),
        ];
        let read = document_with(&body.concat(), &[("word/styles.xml", styles)]);
        assert_eq!(read.markdown, "# one 1\\. two\n\n### three\n\nfour\n");
    }

    #[test]
    fn reads_lists() {
        let numbering = r#"
            <w:abstractNum w:abstractNumId="7"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/></w:lvl><w:lvl w:ilvl="1"><w:numFmt w:val="bullet"/></w:lvl></w:abstractNum>
            <w:abstractNum w:abstractNumId="8"><w:lvl w:ilvl="0"><w:numFmt w:val="none"/></w:lvl></w:abstractNum>
            <w:num w:numId="1"><w:abstractNumId w:val="7"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="8"/></w:num>"#;
        let item = |list: &str, depth: &str, text: &str| {
            with(
                &format!(r#"<w:numPr>{depth}<w:numId w:val="{list}"/></w:numPr>"#),
                &run("", text),
            )
        };
        let deeper = r#"<w:ilvl w:val="1"/>"#;
        let body = [
            item("1", "", "a"),
            item("1", deeper, "b"),
            item("0", "", "c"),
            item("2", "", "d"),
            item("9", "", "e"),
        ];
        let read = document_with(&body.concat(), &[("word/numbering.xml", numbering)]);
        assert_eq!(read.markdown, "1. a\n   -  b\n\nc\n\n-  d\n-  e\n");
    }

    #[test]
    fn reads_lists_that_come_from_a_style() {
        let item = |style: &str| with(&format!(r#"<w:pStyle w:val="{style}"/>"#), &run("", "x"));
        let read = document(&[item("List Bullet 2"), item("List Number")].concat());
        assert_eq!(read.markdown, "-  x\n1. x\n");
    }

    #[test]
    fn reads_tables_and_boxes_once() {
        let inner = format!(
            "<w:tbl><w:tr><w:tc>{}</w:tc></w:tr></w:tbl>",
            paragraph("b")
        );
        let table = format!(
            "<w:tbl><w:tr><w:tc>{}{inner}</w:tc></w:tr></w:tbl>",
            paragraph("a")
        );
        let more = format!(
            "<w:sdt><w:sdtContent>{}</w:sdtContent></w:sdt><w:p><w:r><w:t>d</w:t><w:pict><w:txbxContent>{}</w:txbxContent></w:pict></w:r></w:p>",
            paragraph("c"),
            paragraph("e")
        );
        let read = document(&(table + &more));
        assert_eq!(read.plain, "a\n\nb\n\nc\n\nd\n\ne");
        assert_eq!(read.warnings.len(), 2);
    }

    #[test]
    fn warns_about_other_parts() {
        let parts = [
            ("word/footnotes.xml", "<w:t>note</w:t>"),
            ("word/header1.xml", "<w:t> </w:t><w:x>y</w:x>"),
        ];
        let read = document_with(&paragraph("a"), &parts);
        assert_eq!(
            read.warnings,
            ["the document has footnotes, which was not imported"]
        );
    }

    #[test]
    fn reads_pictures_with_their_size() {
        let body = [
            with(r#"<w:jc w:val="center"/>"#, &drawing("p1", 200.0)),
            with(r#"<w:jc w:val="left"/>"#, &drawing("p2", 535.0)),
            format!("<w:p>{}</w:p>", drawing("p1", 536.0)),
            with(
                r#"<w:jc w:val="center"/>"#,
                &(run("", "text ") + &drawing("p1", 0.0)),
            ),
            format!("<w:p>{}</w:p>", drawing("unknown", 10.0)),
        ];
        let read = document_with(&body.concat(), &PICTURES);
        assert_eq!(
            read.markdown,
            "![](images/one.png \"200 centered\")\n\n![](images/two.png \"535\")\n\n![](images/one.png \"full\")\n\ntext ![](images/one.png)\n"
        );
        assert_eq!(
            read.images,
            [
                ("one.png".to_string(), b"1".to_vec()),
                ("two.png".to_string(), b"2".to_vec())
            ]
        );
        assert!(read.warnings.is_empty());
    }

    #[test]
    fn reads_pictures_without_a_size() {
        let body = r#"<w:p><w:r><wp:anchor><wp:extent cx="952500"/><a:blip r:embed="p1"/><a:blip r:embed="p2"/></wp:anchor><v:imagedata r:id="p3"/></w:r></w:p>"#;
        let read = document_with(body, &PICTURES);
        assert_eq!(
            read.markdown,
            "![](images/one.png)![](images/two.png)![](images/gone.png)\n"
        );
        assert_eq!(
            read.warnings,
            ["the picture gone.png is not inside the Word file"]
        );
        let anchored = r#"<w:p><w:r><wp:anchor><wp:extent cx="952500"/><a:blip r:embed="p1"/></wp:anchor></w:r></w:p>"#;
        assert_eq!(
            document_with(anchored, &PICTURES).markdown,
            "![](images/one.png \"100\")\n"
        );
    }

    #[test]
    fn keeps_a_note_beside_a_picture_as_text() {
        let body = format!(
            "<w:p>{}{}<w:r><w:br/><w:t>[Picture: cookies]</w:t></w:r></w:p>",
            run("", "[Picture: cookies]"),
            drawing("p1", 100.0)
        );
        let read = document_with(&body, &PICTURES);
        assert_eq!(
            read.markdown,
            "\\[Picture: cookies\\]![](images/one.png \"100\")\n\n![](images/cookies.jpg \"medium centered\")\n"
        );
        assert_eq!(read.plain, "[Picture: cookies]");
        let alone = format!(
            "<w:p>{}{}</w:p>",
            run("", "[Picture: cookies]"),
            drawing("p1", 100.0)
        );
        assert_eq!(document_with(&alone, &PICTURES).plain, "[Picture: cookies]");
    }

    #[test]
    fn a_note_ends_a_list() {
        let item = with(r#"<w:pStyle w:val="List Bullet"/>"#, &run("", "x"));
        let read = document(
            &[&item, &paragraph("[Bild: cookies]"), &item]
                .map(String::as_str)
                .concat(),
        );
        assert_eq!(
            read.markdown,
            "-  x\n\n![](images/cookies.jpg \"medium centered\")\n\n-  x\n"
        );
    }

    #[test]
    fn says_when_a_file_is_not_from_word() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.docx");
        std::fs::write(&path, "text").unwrap();
        let error = read(&path, &[]).err().unwrap().to_string();
        assert!(error.contains("is not a Word file"), "{error}");
    }

    proptest! {
        #[test]
        fn reading_changes_no_word(paragraphs in prop::collection::vec((
            prop::sample::select(vec!["", "Title", "List Bullet", "List Number"]),
            prop::collection::vec((
                prop::sample::select(vec!["", "<w:b/>", "<w:i/>", "<w:b/><w:i/>"]),
                "([ -%'-;=?-~äöüß„“–]|&amp;|&lt;|&gt;|</w:t><w:br/><w:t>){0,12}",
            ), 0..5),
        ), 0..5)) {
            let body: String = paragraphs.iter().map(|(style, runs)| {
                let runs: String = runs.iter().map(|(look, text)| run(look, text)).collect();
                with(&format!(r#"<w:pStyle w:val="{style}"/>"#), &runs)
            }).collect();
            let read = document(&body);
            let back = text::plain(&text::parse(&read.markdown), false);
            prop_assert_eq!(words(&back), words(&read.plain), "{}", read.markdown);
        }
    }
}
