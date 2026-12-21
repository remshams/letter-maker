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
                    self.markdown.push(format!(
                        "\n\n{} {}",
                        "#".repeat(level),
                        markdown_plain(pieces).replace("\\\n", " ").trim()
                    ));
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

    use super::*;

    fn document(body: &str) -> Docx {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.docx");
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        zip.start_file(
            "word/document.xml",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        write!(
            zip,
            "<w:document xmlns:w=\"w\"><w:body>{body}</w:body></w:document>"
        )
        .unwrap();
        zip.finish().unwrap();
        read(&path, &["cookies.jpg".into()]).unwrap()
    }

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
}
