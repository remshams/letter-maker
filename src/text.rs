//! The text of a letter as blocks, read from Markdown. Every output is made from these blocks.
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Width {
    /// Email pixels, 0.75 points in the PDF
    Pixels(u32),
    /// Part of the text width
    Share(f64),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Inline {
    Text(String),
    Break,
    Strong(Vec<Inline>),
    Emphasis(Vec<Inline>),
    Link(String, Vec<Inline>),
    /// The look comes from the title: `![Signature](images/name.png "170")` or `"medium centered"`
    Image { file: String, alt: String, width: Option<Width>, centered: bool },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Heading(u8, Vec<Inline>),
    Paragraph(Vec<Inline>),
    List { start: Option<u64>, items: Vec<Vec<Block>> },
    Quote(Vec<Block>),
    Rule,
}

pub fn parse(markdown: &str) -> Vec<Block> {
    let events: Vec<Event> = parser(markdown).collect();
    blocks(&mut events.into_iter().peekable())
}

fn parser(markdown: &str) -> Parser<'_> {
    Parser::new_ext(markdown, Options::ENABLE_YAML_STYLE_METADATA_BLOCKS)
}

/// The English name of a size or position. A number stays as it is.
fn look_word(word: &str) -> Option<String> {
    let word = word.trim().to_lowercase();
    let name = match word.as_str() {
        "small" | "klein" => "small",
        "medium" | "mittel" => "medium",
        "full" | "large" | "voll" | "groß" => "full",
        "centered" | "centred" | "center" | "zentriert" | "mitte" => "centered",
        "left" | "links" => "left",
        _ => return word.parse::<u32>().ok().filter(|width| *width > 0).map(|width| width.to_string()),
    };
    Some(name.into())
}

/// Width and position from a picture title. Any other title is only a title.
fn look(title: &str) -> (Option<Width>, bool) {
    let Some(words) = title.split([' ', ',']).filter(|word| !word.is_empty()).map(look_word).collect::<Option<Vec<_>>>() else {
        return (None, false);
    };
    let width = words.iter().find_map(|word| match word.as_str() {
        "small" => Some(Width::Share(0.35)),
        "medium" => Some(Width::Share(2.0 / 3.0)),
        "full" => Some(Width::Share(1.0)),
        word => word.parse().ok().map(Width::Pixels),
    });
    (width, words.iter().any(|word| word == "centered"))
}

/// A line like `[Picture: cookies.jpg, small]` as the name of the file and the title for the Markdown picture.
/// Without a size or position the picture is medium and centered.
pub fn note(line: &str) -> Option<(String, String)> {
    let (label, mut rest) = line.trim().strip_prefix('[')?.strip_suffix(']')?.split_once(':')?;
    if !matches!(label.trim().to_lowercase().as_str(), "picture" | "bild") {
        return None;
    }
    let mut words = Vec::new();
    // A comma can also be part of the file name.
    while let Some((before, last)) = rest.rsplit_once(',') {
        let Some(found) = last.split_whitespace().map(look_word).collect::<Option<Vec<_>>>() else { break };
        words.extend(found);
        rest = before;
    }
    let file = rest.trim().trim_matches(['"', '„', '“', '”']);
    let size = words.iter().find(|word| !matches!(word.as_str(), "centered" | "left")).map_or("medium", |word| word);
    let position = if words.iter().any(|word| word == "left") { "" } else { " centered" };
    (!file.is_empty()).then(|| (file.to_string(), format!("{size}{position}")))
}

/// The supplied picture that a text means. The letter may differ in upper case, the folder or a missing file ending.
fn supplied<'a>(file: &str, names: &'a [String]) -> Option<&'a String> {
    // macOS can store "ä" as two characters.
    let same = |name: &str| name.nfc().collect::<String>().to_lowercase();
    let wanted = same(file.rsplit(['/', '\\']).next().unwrap_or(file));
    names.iter().find(|name| same(name) == wanted).or_else(|| {
        let mut found = names.iter().filter(|name| same(name).rsplit_once('.').is_some_and(|(stem, _)| stem == wanted));
        found.next().filter(|_| found.next().is_none())
    })
}

/// A picture as Markdown
pub fn picture(file: &str, alt: &str, title: &str) -> String {
    let file = if file.contains([' ', '(', ')']) { format!("<{file}>") } else { file.into() };
    let title = if title.is_empty() { String::new() } else { format!(" \"{}\"", title.replace('"', "\\\"")) };
    format!("![{}]({file}{title})", escape(alt).replace('\n', " "))
}

/// The Markdown for a line that is a picture note. A picture that was not supplied keeps its name, so that `build` stops there.
pub fn note_picture(line: &str, names: &[String]) -> Option<String> {
    let (file, title) = note(line)?;
    let name = supplied(&file, names).map_or_else(|| file.rsplit(['/', '\\']).next().unwrap_or(&file), |name| name);
    Some(picture(&format!("images/{name}"), "", &title))
}

/// Replaces the picture notes in a Markdown file and corrects the paths of the supplied pictures.
pub fn place_pictures(markdown: &str, names: &[String]) -> String {
    let mut lines: Vec<String> = Vec::new();
    for line in markdown.split('\n') {
        // Some programs write \[ instead of [.
        let Some(picture) = note_picture(&line.replace('\\', ""), names) else {
            lines.push(line.into());
            continue;
        };
        // The paragraph ends before the picture, so it needs no line break.
        if let Some(last) = lines.last_mut().filter(|last| last.ends_with('\\')) {
            last.pop();
        }
        lines.extend([String::new(), picture, String::new()]);
    }
    let mut out = lines.join("\n");

    let mut changes = Vec::new();
    let text = out.clone();
    let mut events = parser(&text).into_offset_iter();
    while let Some((event, range)) = events.next() {
        let Event::Start(Tag::Image { dest_url, title, .. }) = event else { continue };
        let mut alt = String::new();
        for (event, _) in events.by_ref() {
            match event {
                Event::End(TagEnd::Image) => break,
                Event::Text(part) | Event::Code(part) => alt += &part,
                Event::SoftBreak => alt.push(' '),
                _ => {}
            }
        }
        if let Some(name) = supplied(&dest_url.replace("%20", " "), names) {
            changes.push((range, picture(&format!("images/{name}"), &alt, &title)));
        }
    }
    for (range, picture) in changes.into_iter().rev() {
        out.replace_range(range, &picture);
    }
    out
}

/// True for a paragraph that holds nothing but a centered picture
pub fn centered(inlines: &[Inline]) -> bool {
    inlines.iter().all(|inline| match inline {
        Inline::Image { .. } | Inline::Break => true,
        Inline::Text(text) => text.trim().is_empty(),
        _ => false,
    }) && inlines.iter().any(|inline| matches!(inline, Inline::Image { centered: true, .. }))
}

type Events<'a> = std::iter::Peekable<std::vec::IntoIter<Event<'a>>>;

/// Reads blocks up to the end tag of the parent, which it consumes.
fn blocks(events: &mut Events) -> Vec<Block> {
    let mut out = Vec::new();
    while let Some(event) = events.peek() {
        match event {
            Event::End(_) => {
                events.next();
                break;
            }
            Event::Rule => {
                events.next();
                out.push(Block::Rule);
            }
            Event::Start(tag) => {
                let tag = tag.clone();
                match tag {
                    Tag::Heading { level, .. } => {
                        events.next();
                        out.push(Block::Heading(level as u8, inlines(events)));
                    }
                    Tag::Paragraph | Tag::CodeBlock(_) | Tag::HtmlBlock => {
                        events.next();
                        out.push(Block::Paragraph(inlines(events)));
                    }
                    Tag::MetadataBlock(_) => {
                        events.next();
                        inlines(events);
                    }
                    Tag::BlockQuote(_) => {
                        events.next();
                        out.push(Block::Quote(blocks(events)));
                    }
                    Tag::List(start) => {
                        events.next();
                        let mut items = Vec::new();
                        while let Some(Event::Start(Tag::Item)) = events.next() {
                            items.push(blocks(events));
                        }
                        out.push(Block::List { start, items });
                    }
                    // The text of a tight list item has no paragraph around it.
                    _ => out.push(Block::Paragraph(inlines(events))),
                }
            }
            _ => out.push(Block::Paragraph(inlines(events))),
        }
    }
    out
}

/// Reads inline content. Consumes the end tag of its parent, but stops before a block that starts inside a tight list item.
fn inlines(events: &mut Events) -> Vec<Inline> {
    let mut out = Vec::new();
    while let Some(event) = events.peek() {
        match event {
            // `blocks` has to see the end of the list item.
            Event::End(TagEnd::Item) => break,
            Event::End(_) => {
                events.next();
                break;
            }
            Event::Start(Tag::List(_) | Tag::Paragraph | Tag::BlockQuote(_) | Tag::Heading { .. }) => break,
            _ => {}
        }
        match events.next().unwrap() {
            Event::Text(text) | Event::Code(text) | Event::Html(text) | Event::InlineHtml(text) => push_text(&mut out, &text),
            Event::SoftBreak => push_text(&mut out, " "),
            Event::HardBreak => out.push(Inline::Break),
            Event::Start(Tag::Strong) => out.push(Inline::Strong(inlines(events))),
            Event::Start(Tag::Emphasis) => out.push(Inline::Emphasis(inlines(events))),
            Event::Start(Tag::Link { dest_url, .. }) => out.push(Inline::Link(dest_url.to_string(), inlines(events))),
            Event::Start(Tag::Image { dest_url, title, .. }) => {
                let alt = plain_inlines(&inlines(events));
                let (width, centered) = look(&title);
                out.push(Inline::Image { file: dest_url.to_string(), alt, width, centered });
            }
            Event::Start(_) => out.extend(inlines(events)),
            _ => {}
        }
    }
    out
}

fn push_text(out: &mut Vec<Inline>, text: &str) {
    match out.last_mut() {
        Some(Inline::Text(last)) => last.push_str(text),
        _ => out.push(Inline::Text(text.to_string())),
    }
}

fn plain_inlines(inlines: &[Inline]) -> String {
    inlines
        .iter()
        .map(|inline| match inline {
            Inline::Text(text) => text.clone(),
            Inline::Break => "\n".into(),
            Inline::Strong(inner) | Inline::Emphasis(inner) => plain_inlines(inner),
            Inline::Link(_, inner) => plain_inlines(inner),
            Inline::Image { .. } => String::new(),
        })
        .collect()
}

/// The text without formatting, with an empty line between paragraphs. Links are written out with `links`.
pub fn plain(blocks: &[Block], links: bool) -> String {
    let inline = |inlines: &[Inline]| {
        let mut text = plain_inlines(inlines);
        if links {
            for url in urls(inlines) {
                if !text.contains(url.trim_start_matches("mailto:")) {
                    text += &format!(" ({url})");
                }
            }
        }
        text
    };
    let parts: Vec<String> = blocks
        .iter()
        .map(|block| match block {
            Block::Heading(_, inner) | Block::Paragraph(inner) => inline(inner),
            Block::Quote(inner) => plain(inner, links),
            Block::Rule => String::new(),
            Block::List { start, items } => items
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    let marker = match start {
                        _ if !links => String::new(),
                        Some(first) => format!("{}. ", first + i as u64),
                        None => "- ".into(),
                    };
                    marker + &plain(item, links).replace("\n\n", "\n")
                })
                .collect::<Vec<_>>()
                .join("\n"),
        })
        .filter(|part| !part.trim().is_empty())
        .collect();
    parts.join("\n\n")
}

fn urls(inlines: &[Inline]) -> Vec<&str> {
    inlines
        .iter()
        .flat_map(|inline| match inline {
            Inline::Link(url, _) => vec![url.as_str()],
            Inline::Strong(inner) | Inline::Emphasis(inner) => urls(inner),
            _ => vec![],
        })
        .collect()
}

/// The files of all pictures in the text
pub fn pictures(blocks: &[Block]) -> Vec<String> {
    fn inline(inlines: &[Inline], out: &mut Vec<String>) {
        for item in inlines {
            match item {
                Inline::Image { file, .. } => out.push(file.clone()),
                Inline::Strong(inner) | Inline::Emphasis(inner) | Inline::Link(_, inner) => inline(inner, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for block in blocks {
        match block {
            Block::Heading(_, inner) | Block::Paragraph(inner) => inline(inner, &mut out),
            Block::Quote(inner) => out.extend(pictures(inner)),
            Block::List { items, .. } => items.iter().for_each(|item| out.extend(pictures(item))),
            Block::Rule => {}
        }
    }
    out
}

/// Makes plain text safe to stand in Markdown, so that "1. Advent" does not become a list.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let entity = c == '&' && chars.peek().is_some_and(|next| next.is_alphanumeric() || *next == '#');
        if entity || matches!(c, '\\' | '*' | '_' | '`' | '[' | ']' | '<') {
            out.push('\\');
        }
        out.push(c);
    }
    out.split('\n').map(escape_line).collect::<Vec<_>>().join("\n")
}

fn escape_line(line: &str) -> String {
    let line = line.trim_start();
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && line[digits..].starts_with(['.', ')']) {
        return format!("{}\\{}", &line[..digits], &line[digits..]);
    }
    if line.starts_with(['#', '-', '+', '>', '=', '~']) { format!("\\{line}") } else { line.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escaped_text_reads_back_unchanged() {
        for text in ["1. Advent", "- ein Strich", "5 * 3 < 20 & [x] _y_", "# kein Titel", "a\\b", "2024) x", "===", "&amp;"] {
            assert_eq!(plain(&parse(&escape(text)), false), text);
        }
    }

    #[test]
    fn reads_lists_inside_lists() {
        let blocks = parse("- one\n  - two\n- three\n\nend **bold**");
        assert_eq!(plain(&blocks, true), "- one\n- two\n- three\n\nend bold");
        let Block::List { items, .. } = &blocks[0] else { panic!() };
        assert_eq!(items.len(), 2);
        assert!(matches!(items[0][1], Block::List { .. }));
    }

    #[test]
    fn reads_a_picture_with_a_width() {
        assert_eq!(pictures(&parse("![Name](images/a.png \"170\")")), ["images/a.png"]);
        assert_eq!(look("170"), (Some(Width::Pixels(170)), false));
        assert_eq!(look("full centered"), (Some(Width::Share(1.0)), true));
        assert_eq!(look("My small dog"), (None, false));
    }

    #[test]
    fn reads_picture_notes() {
        let read = |line| note(line).map(|(file, title)| format!("{file}|{title}"));
        assert_eq!(read("[Picture: cookies.jpg]").unwrap(), "cookies.jpg|medium centered");
        assert_eq!(read(" [bild: Anna, Paul.jpg, klein, links] ").unwrap(), "Anna, Paul.jpg|small");
        assert_eq!(read("[Picture: a.jpg, 380]").unwrap(), "a.jpg|380 centered");
        assert_eq!(read("[Picture: a.jpg, tiny]").unwrap(), "a.jpg, tiny|medium centered");
        assert_eq!(read("[Foto: Anna Müller]"), None);
        assert_eq!(read("See [Picture: a.jpg]"), None);
        assert_eq!(read("[Picture: ]"), None);
    }

    #[test]
    fn finds_the_supplied_picture() {
        let names = ["Pla\u{308}tzchen.JPG", "a.jpg", "a.png"].map(String::from);
        assert_eq!(supplied("plätzchen", &names), Some(&names[0]));
        assert_eq!(supplied("fotos/a.png", &names), Some(&names[2]));
        assert_eq!(supplied("a", &names), None);
    }

    #[test]
    fn places_pictures_in_markdown() {
        let names = ["my cookies.jpg".to_string()];
        assert_eq!(
            place_pictures("one\\\n\\[Picture: my cookies\\]\ntwo ![*Our* cat](pics/my%20cookies.jpg \"380\") and ![](other.jpg)", &names),
            "one\n\n![](<images/my cookies.jpg> \"medium centered\")\n\ntwo ![Our cat](<images/my cookies.jpg> \"380\") and ![](other.jpg)"
        );
    }
}
