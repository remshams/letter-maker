//! Reads the text and the pictures of a Word file. The look of the document is left behind.
use std::{
    collections::HashMap,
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

/// The value of a property such as `<w:jc w:val="center"/>`
fn value<'a>(properties: Option<Node<'a, '_>>, name: &str) -> Option<&'a str> {
    attr(child(properties?, name)?, "val")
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

/// What a paragraph is
enum Kind {
    Heading(usize),
    Item { bullet: bool, depth: usize },
    Text,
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
    /// The levels in Word of the last item and the items around it. Empty when the text does not end with a list.
    list: Vec<usize>,
}

pub fn read(path: &Path, names: &[String]) -> Result<Docx> {
    let bytes = std::fs::read(path)?;
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|_| {
        anyhow!(
            "{} is not a Word file. Save it as .docx again.",
            path.display()
        )
    })?;
    let document = xml(&mut archive, "word/document.xml").context("the Word file has no text")?;
    let tree = Document::parse(&document)?;
    let body = tree
        .descendants()
        .find(|node| node.has_tag_name_local("body"))
        .context("the Word file has no text")?;

    let mut reader = Reader {
        names,
        targets: relations(&mut archive),
        styles: styles(&mut archive),
        bullets: bullets(&mut archive),
        images: Vec::new(),
        warnings: [other_parts(&mut archive), other_content(&tree)].concat(),
        markdown: Vec::new(),
        plain: Vec::new(),
        list: Vec::new(),
    };
    reader.blocks(body);
    let images = images(&mut archive, &reader.images, &mut reader.warnings);
    Ok(Docx {
        markdown: reader.markdown.concat().trim().to_string() + "\n",
        plain: reader.plain.join("\n\n"),
        images,
        warnings: reader.warnings,
    })
}

/// Deleted text, formatting and the older copy of the same drawing
const IGNORED: [&str; 6] = ["del", "moveFrom", "pPr", "rPr", "Fallback", "instrText"];

fn not_imported(what: &str) -> String {
    format!(
        "not imported from the document: {what}. If the letter needs it, write it into the normal text of the document and import that into a new folder."
    )
}

/// A warning for each kind of text outside of the document that is not imported
fn other_parts(archive: &mut Archive) -> Vec<String> {
    let files: Vec<String> = archive.file_names().flatten().map(Into::into).collect();
    let mut has_text = |name: &str| {
        parsed(archive, name, |tree| {
            tree.descendants()
                .filter(|node| node.has_tag_name_local("t"))
                .any(|node| !node.text().unwrap_or("").trim().is_empty())
        })
    };
    [
        ("word/footnotes", "footnotes"),
        ("word/endnotes", "endnotes"),
        // A document can have several, for example one for the first page.
        ("word/header", "a page header"),
        ("word/footer", "a page footer"),
    ]
    .into_iter()
    .filter(|(start, _)| {
        files
            .iter()
            .any(|name| name.starts_with(start) && has_text(name))
    })
    .map(|(_, what)| not_imported(what))
    .collect()
}

/// A warning for each kind of content in the document that is not imported
fn other_content(tree: &Document) -> Vec<String> {
    [
        ("sym", "symbols"),
        ("textpath", "WordArt"),
        ("altChunk", "another document inside it"),
        ("relIds", "SmartArt"),
        ("chart", "a chart"),
    ]
    .into_iter()
    .filter(|(tag, _)| {
        tree.descendants()
            .filter(|node| node.has_tag_name_local(tag))
            .any(|node| !node.ancestors().any(is_ignored))
    })
    .map(|(_, what)| not_imported(what))
    .collect()
}

/// The pictures of the text, each one once
fn images(
    archive: &mut Archive,
    targets: &[String],
    warnings: &mut Vec<String>,
) -> Vec<(String, Vec<u8>)> {
    let mut images: Vec<(String, Vec<u8>)> = Vec::new();
    for target in targets {
        let name = file_name(target);
        if images.iter().any(|(known, _)| *known == name) {
            continue;
        }
        // A path is relative to the folder of the document.
        let inside = format!("word/{target}");
        let inside = target.strip_prefix('/').unwrap_or(&inside);
        match part(archive, inside) {
            Some(bytes) => images.push((name, bytes)),
            None => warnings.push(format!("the picture {name} is not inside the Word file")),
        }
    }
    images
}

fn file_name(target: &str) -> String {
    target.rsplit('/').next().unwrap_or(target).to_string()
}

/// What `read` finds in a part. Nothing when the part is missing or broken.
fn parsed<T: Default>(archive: &mut Archive, name: &str, read: impl Fn(&Document) -> T) -> T {
    xml(archive, name)
        .and_then(|text| Document::parse(&text).ok().map(|tree| read(&tree)))
        .unwrap_or_default()
}

fn relations(archive: &mut Archive) -> HashMap<String, String> {
    parsed(archive, "word/_rels/document.xml.rels", |tree| {
        tree.descendants()
            .filter_map(|node| {
                Some((
                    attr(node, "Id")?.to_string(),
                    attr(node, "Target")?.to_string(),
                ))
            })
            .collect()
    })
}

fn styles(archive: &mut Archive) -> HashMap<String, String> {
    parsed(archive, "word/styles.xml", |tree| {
        tree.descendants()
            .filter(|node| node.has_tag_name_local("style"))
            .filter_map(|node| {
                Some((
                    attr(node, "styleId")?.to_string(),
                    attr(child(node, "name")?, "val")?.to_lowercase(),
                ))
            })
            .collect()
    })
}

/// Says for each list and level if it has bullets instead of numbers.
fn bullets(archive: &mut Archive) -> HashMap<(String, String), bool> {
    parsed(archive, "word/numbering.xml", |tree| {
        let mut out = HashMap::new();
        for list in tree.descendants() {
            let kind = value(Some(list), "abstractNumId");
            let (Some(id), Some(kind)) = (attr(list, "numId"), kind) else {
                continue;
            };
            let Some(definition) = tree.descendants().find(|node| {
                node.has_tag_name_local("abstractNum") && attr(*node, "abstractNumId") == Some(kind)
            }) else {
                continue;
            };
            for level in definition.children() {
                if let Some(depth) = attr(level, "ilvl") {
                    let bullet =
                        matches!(value(Some(level), "numFmt"), None | Some("bullet" | "none"));
                    out.insert((id.to_string(), depth.to_string()), bullet);
                }
            }
        }
        out
    })
}

impl<'i> Reader<'_> {
    fn blocks(&mut self, parent: Node) {
        for node in parent.children() {
            match node.tag_name().name() {
                "p" => self.paragraph(node),
                "tbl" => {
                    self.warnings
                        .push("a table was imported as single paragraphs".into());
                    self.blocks(node);
                }
                "tr" | "tc" | "sdt" | "sdtContent" | "ins" | "moveTo" | "customXml"
                | "smartTag" => self.blocks(node),
                _ => {}
            }
        }
    }

    fn paragraph(&mut self, node: Node) {
        let properties = child(node, "pPr");
        let style = self.style(properties);
        let mut pieces = Vec::new();
        let mut boxes = Vec::new();
        self.runs(node, &Look::default(), &mut pieces, &mut boxes);
        if value(properties, "jc") == Some("center") {
            center_pictures(&mut pieces);
        }
        let kind = heading_level(&style)
            .map(Kind::Heading)
            .or_else(|| self.list(properties, &style))
            .unwrap_or(Kind::Text);
        for pieces in split_notes(pieces) {
            self.part(&pieces, &kind);
        }
        for content in boxes {
            self.blocks(content);
        }
    }

    fn style(&self, properties: Option<Node>) -> String {
        let id = value(properties, "pStyle").unwrap_or("");
        self.styles
            .get(id)
            .cloned()
            .unwrap_or_else(|| id.to_lowercase())
    }

    /// The list that a paragraph belongs to, from its own numbering or its style
    fn list(&self, properties: Option<Node>, style: &str) -> Option<Kind> {
        let numbering = properties.and_then(|node| child(node, "numPr"));
        if let Some(id) = value(numbering, "numId").filter(|id| *id != "0") {
            let depth = value(numbering, "ilvl").unwrap_or("0");
            let key = (id.to_string(), depth.to_string());
            return Some(Kind::Item {
                bullet: self.bullets.get(&key).copied().unwrap_or(true),
                depth: depth.parse().unwrap_or(0),
            });
        }
        let bullet = style.starts_with("list bullet");
        (bullet || style.starts_with("list number")).then_some(Kind::Item { bullet, depth: 0 })
    }

    /// A paragraph, or the part of it before or after a picture note, or the note
    fn part(&mut self, pieces: &[Piece], kind: &Kind) {
        let plain = plain(pieces);
        if !has_image(pieces)
            && let Some(picture) = text::note_picture(&plain, self.names, &mut self.warnings)
        {
            self.add(&Kind::Text, &picture);
            return;
        }
        if !plain.trim().is_empty() {
            self.plain.push(plain.clone());
        }
        let mut markdown = markdown(pieces);
        // Some formatting cannot be written in Markdown, for example bold that ends in the middle of a word after a dot.
        let read_back = text::plain(&text::parse(&markdown), false);
        if text::words(&read_back) != text::words(&plain) {
            markdown = markdown_plain(pieces);
            self.warnings.push(format!(
                "bold and italics were left out in \"{}\"",
                plain.trim().chars().take(40).collect::<String>()
            ));
        }
        if let Kind::Heading(_) = kind {
            markdown = markdown_plain(pieces).replace("\\\n", " ");
        }
        self.add(kind, markdown.trim());
    }

    fn add(&mut self, kind: &Kind, markdown: &str) {
        if markdown.is_empty() {
            return;
        }
        let mut levels = std::mem::take(&mut self.list);
        // Items of one list have no empty line between them.
        let mut gap = "\n\n";
        let markdown = match *kind {
            Kind::Heading(level) => text::heading(level, markdown),
            Kind::Item { bullet, depth } => {
                if !levels.is_empty() {
                    gap = "\n";
                }
                // Word can skip a level, but Markdown would read such an item as code.
                levels.retain(|level| *level < depth);
                self.list = [levels, vec![depth]].concat();
                item(bullet, self.list.len() - 1, markdown)
            }
            Kind::Text => markdown.to_string(),
        };
        self.markdown.push(format!("{gap}{markdown}"));
    }

    /// Collects the text and pictures of a paragraph. The content of text boxes goes into `boxes`.
    fn runs<'a>(
        &mut self,
        parent: Node<'a, 'i>,
        look: &Look,
        pieces: &mut Vec<Piece>,
        boxes: &mut Vec<Node<'a, 'i>>,
    ) {
        for node in parent.children() {
            self.element(node, look, pieces, boxes);
        }
    }

    fn element<'a>(
        &mut self,
        node: Node<'a, 'i>,
        look: &Look,
        pieces: &mut Vec<Piece>,
        boxes: &mut Vec<Node<'a, 'i>>,
    ) {
        if let Some(text) = characters(node) {
            push(pieces, text, look);
            return;
        }
        match node.tag_name().name() {
            "txbxContent" => boxes.push(node),
            "blip" | "imagedata" => pieces.extend(self.picture(node)),
            _ => {
                if let Some(look) = self.look(node, look) {
                    self.runs(node, &look, pieces, boxes);
                }
            }
        }
    }

    /// The look of the text in this element, or None if the text is not part of the letter
    fn look(&self, node: Node, parent: &Look) -> Option<Look> {
        if is_ignored(node) {
            return None;
        }
        let mut look = parent.clone();
        if node.has_tag_name_local("hyperlink") {
            look.link = attr(node, "id")
                .and_then(|id| self.targets.get(id))
                .cloned();
        }
        if node.has_tag_name_local("r") {
            let properties = child(node, "rPr");
            if on(properties, "vanish") {
                return None;
            }
            look.bold = on(properties, "b");
            look.italic = on(properties, "i");
        }
        Some(look)
    }

    fn picture(&mut self, node: Node) -> Option<Piece> {
        let id = attr(node, "embed").or(attr(node, "id"))?;
        let target = self.targets.get(id)?;
        self.images.push(target.clone());
        Some(Piece::Image(file_name(target), size(node)))
    }
}

fn item(bullet: bool, depth: usize, markdown: &str) -> String {
    let indent = "   ".repeat(depth);
    let marker = if bullet { "-  " } else { "1. " };
    let lines = markdown.replace('\n', &format!("\n{indent}   "));
    format!("{indent}{marker}{lines}")
}

fn is_ignored(node: Node) -> bool {
    // Word writes an emoji as symEx, and as text only in the older copy.
    let is_emoji = node.has_tag_name_local("Fallback")
        && node
            .prev_siblings()
            .any(|newer| child(newer, "symEx").is_some());
    IGNORED.contains(&node.tag_name().name()) && !is_emoji
}

/// The text that an element stands for
fn characters<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    match node.tag_name().name() {
        "t" => Some(node.text().unwrap_or("")),
        "tab" | "ptab" => Some(" "),
        "noBreakHyphen" => Some("\u{2011}"),
        "br" | "cr" => Some(line_break(attr(node, "type"))),
        _ => None,
    }
}

/// Page and column breaks have no meaning in a letter, but they stand between two words.
fn line_break(kind: Option<&str>) -> &'static str {
    match kind {
        None | Some("textWrapping") => "\n",
        _ => " ",
    }
}

fn heading_level(style: &str) -> Option<usize> {
    if style == "title" {
        return Some(1);
    }
    let level: usize = style.strip_prefix("heading ")?.parse().ok()?;
    Some(level.min(3))
}

/// Centers pictures that stand alone. The text of a letter is always on the left.
fn center_pictures(pieces: &mut [Piece]) {
    if !plain(pieces).trim().is_empty() {
        return;
    }
    for piece in pieces {
        if let Piece::Image(_, title) = piece {
            *title = format!("{title} centered").trim_start().into();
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
    let mut parts = vec![Vec::new()];
    for line in lines(pieces) {
        if text::is_note(&plain(&line)) && !has_image(&line) {
            parts.extend([line, Vec::new()]);
            continue;
        }
        let part = parts.last_mut().unwrap();
        if !part.is_empty() {
            push(part, "\n", &Look::default());
        }
        for piece in line {
            add_piece(part, piece);
        }
    }
    parts
}

fn lines(pieces: Vec<Piece>) -> Vec<Vec<Piece>> {
    let mut lines = vec![Vec::new()];
    for piece in pieces {
        let Piece::Text(text, look) = piece else {
            lines.last_mut().unwrap().push(piece);
            continue;
        };
        let mut parts = text.split('\n');
        push(lines.last_mut().unwrap(), parts.next().unwrap_or(""), &look);
        lines.extend(parts.map(|part| vec![Piece::Text(part.into(), look.clone())]));
    }
    lines
}

fn add_piece(pieces: &mut Vec<Piece>, piece: Piece) {
    match piece {
        Piece::Text(text, look) => push(pieces, &text, &look),
        image => pieces.push(image),
    }
}

fn push(pieces: &mut Vec<Piece>, text: &str, look: &Look) {
    match pieces.last_mut() {
        Some(Piece::Text(last, last_look)) if last_look == look => last.push_str(text),
        _ => pieces.push(Piece::Text(text.to_string(), look.clone())),
    }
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
                out += &text::escape_lines(&std::mem::take(&mut text));
                out += &image(name, title);
            }
        }
    }
    out + &text::escape_lines(text.trim())
}

fn markdown(pieces: &[Piece]) -> String {
    let mut out = String::new();
    for piece in pieces {
        out += &match piece {
            Piece::Text(text, look) => formatted(text, look, out.is_empty() || out.ends_with('\n')),
            Piece::Image(name, title) => image(name, title),
        };
    }
    // Markdown would show a line break at the end of a paragraph as a backslash.
    let mut out = out.as_str();
    while let Some(rest) = out.trim_end_matches(' ').strip_suffix("\\\n") {
        out = rest;
    }
    out.trim().to_string()
}

/// Text with stars and links around it. Spaces have to stand outside of the stars.
fn formatted(text: &str, look: &Look, starts_line: bool) -> String {
    let inner = text.trim();
    let breaks = |space: &str| space.replace('\n', "\\\n");
    if inner.is_empty() {
        return breaks(text);
    }
    let (before, after) = text.split_once(inner).unwrap_or_default();
    let marks = "*".repeat(2 * usize::from(look.bold) + usize::from(look.italic));
    // Only the start of a line needs the escape for lists and headings.
    let safe = if starts_line || before.contains('\n') {
        text::escape_lines(inner)
    } else {
        text::escape_lines(&format!("x{inner}"))[1..].to_string()
    };
    let part = format!("{marks}{safe}{marks}");
    let part = match &look.link {
        Some(link) => format!("[{part}](<{link}>)"),
        None => part,
    };
    breaks(before) + &part + &breaks(after)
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
    fn leaves_out_breaks_at_the_end_but_no_backslash() {
        let read = document(
            r#"<w:p><w:r><w:t>C:\</w:t><w:br/><w:t xml:space="preserve"> </w:t><w:br/></w:r></w:p>"#,
        );
        assert_eq!(read.markdown, "C:\\\\\n");
        assert!(read.warnings.is_empty());
    }

    #[test]
    fn escapes_only_the_start_of_a_line() {
        let read = document(&format!(
            "<w:p>{}{}<w:r><w:br/></w:r>{}</w:p>",
            run("", "# a "),
            run("<w:i/>", "# b"),
            run("<w:i/>", "# c")
        ));
        assert_eq!(read.markdown, "\\# a *# b*\\\n*\\# c*\n");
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
            r#"<w:p><w:r><w:t>a</w:t><w:tab/><w:t>b</w:t><w:noBreakHyphen/><w:t>c</w:t><w:br w:type="page"/><w:t>x</w:t><w:ptab/><w:t>y</w:t><w:br w:type="textWrapping"/><w:t>1. d</w:t><w:cr/></w:r></w:p>"#,
        );
        assert_eq!(read.markdown, "a b\u{2011}c x y\\\n1\\. d\n");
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
    fn keeps_items_that_skip_a_level() {
        let item = |depth: &str| {
            let list =
                format!(r#"<w:numPr><w:ilvl w:val="{depth}"/><w:numId w:val="1"/></w:numPr>"#);
            with(&list, &run("", depth))
        };
        let body = [
            item("0"),
            item("2"),
            item("2"),
            item("1"),
            paragraph("x"),
            item("2"),
        ];
        let read = document(&body.concat());
        assert_eq!(
            read.markdown,
            "-  0\n   -  2\n   -  2\n   -  1\n\nx\n\n-  2\n"
        );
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
    fn reads_an_emoji() {
        let read = document(
            "<w:p><w:r><mc:AlternateContent><mc:Choice><w:symEx/></mc:Choice><mc:Fallback><w:t>😊</w:t></mc:Fallback></mc:AlternateContent></w:r></w:p>",
        );
        assert_eq!(read.plain, "😊");
    }

    #[test]
    fn reads_a_text_box_with_an_emoji_once() {
        let emoji = "<w:p><w:r><w:t>Party </w:t><mc:AlternateContent><mc:Choice><w:symEx/></mc:Choice><mc:Fallback><w:t>😊</w:t></mc:Fallback></mc:AlternateContent></w:r></w:p>";
        let text = format!("<w:txbxContent>{emoji}</w:txbxContent>");
        let read = document(&format!(
            "<w:p><w:r><mc:AlternateContent><mc:Choice>{text}</mc:Choice><mc:Fallback>{text}</mc:Fallback></mc:AlternateContent></w:r></w:p>"
        ));
        assert_eq!(read.plain, "Party 😊");
    }

    #[test]
    fn warns_about_other_content() {
        let read = document(&format!(
            "<w:smartTag>{}</w:smartTag><w:sym/><w:sym/><w:altChunk/><w:del><w:chart/></w:del>",
            paragraph("a")
        ));
        assert_eq!(read.plain, "a");
        assert_eq!(
            read.warnings,
            [
                not_imported("symbols"),
                not_imported("another document inside it")
            ]
        );
    }

    #[test]
    fn warns_about_other_parts() {
        let parts = [
            ("word/footnotes.xml", "<w:t>note</w:t>"),
            ("word/header1.xml", "<w:t> </w:t><w:x>y</w:x>"),
            ("word/header2.xml", "<w:t>page</w:t>"),
            ("word/footer1.xml", "<w:t> </w:t>"),
        ];
        let read = document_with(&paragraph("a"), &parts);
        assert_eq!(
            read.warnings,
            [
                "not imported from the document: footnotes. If the letter needs it, write it into the normal text of the document and import that into a new folder.",
                &not_imported("a page header")
            ]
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
            prop::option::of(0..4),
            prop::collection::vec((
                prop::sample::select(vec!["", "<w:b/>", "<w:i/>", "<w:b/><w:i/>"]),
                "([ -%'-;=?-~äöüß„“–]|&amp;|&lt;|&gt;|</w:t><w:br/><w:t>){0,12}",
            ), 0..5),
        ), 0..5)) {
            let body: String = paragraphs.iter().map(|(style, depth, runs)| {
                let runs: String = runs.iter().map(|(look, text)| run(look, text)).collect();
                let list = depth.map_or(String::new(), |depth| {
                    format!(r#"<w:numPr><w:ilvl w:val="{depth}"/><w:numId w:val="1"/></w:numPr>"#)
                });
                with(&format!(r#"<w:pStyle w:val="{style}"/>{list}"#), &runs)
            }).collect();
            let read = document(&body);
            let back = text::plain(&text::parse(&read.markdown), false);
            prop_assert_eq!(text::words(&back), text::words(&read.plain), "{}", read.markdown);
        }
    }
}
