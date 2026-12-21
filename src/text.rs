//! The text of a letter as blocks, read from Markdown. Every output is made from these blocks.
use std::{iter::Peekable, num::NonZeroU32};

use pulldown_cmark::{Event, Parser, Tag, TagEnd};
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
    Image {
        file: String,
        alt: String,
        width: Option<Width>,
        centered: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Heading(u8, Vec<Inline>),
    Paragraph(Vec<Inline>),
    List {
        start: Option<u64>,
        items: Vec<Vec<Block>>,
    },
    Quote(Vec<Block>),
    Rule,
}

pub fn parse(markdown: &str) -> Vec<Block> {
    blocks(&mut parser(markdown).peekable())
}

fn parser(markdown: &str) -> Parser<'_> {
    Parser::new(markdown)
}

/// The widest picture in email pixels, the width of the text
pub const WIDEST: u32 = 536;

/// A word for the size or the position of a picture
#[derive(Debug, Clone, Copy, PartialEq)]
enum Look {
    Small,
    Medium,
    Full,
    Pixels(NonZeroU32),
    Centered,
    Left,
}

/// The words for each size and position
const LOOK_WORDS: [(Look, &[&str]); 5] = [
    (Look::Small, &["small", "klein"]),
    (Look::Medium, &["medium", "mittel"]),
    (Look::Full, &["full", "large", "voll", "groß"]),
    (
        Look::Centered,
        &["centered", "centred", "center", "zentriert", "mitte"],
    ),
    (Look::Left, &["left", "links"]),
];

impl Look {
    fn width(self) -> Option<Width> {
        match self {
            Look::Small => Some(Width::Share(0.35)),
            Look::Medium => Some(Width::Share(2.0 / 3.0)),
            Look::Full => Some(Width::Share(1.0)),
            Look::Pixels(pixels) => Some(Width::Pixels(pixels.get())),
            Look::Centered | Look::Left => None,
        }
    }

    /// The English word, which picture titles use
    fn name(self) -> String {
        match self {
            Look::Small => "small".into(),
            Look::Medium => "medium".into(),
            Look::Full => "full".into(),
            Look::Pixels(pixels) => pixels.to_string(),
            Look::Centered => "centered".into(),
            Look::Left => "left".into(),
        }
    }
}

/// The size or position that a word means, in English or German, or a width in pixels
fn look_word(word: &str) -> Option<Look> {
    let word = word.trim().to_lowercase();
    LOOK_WORDS
        .iter()
        .find(|(_, words)| words.contains(&word.as_str()))
        .map(|(look, _)| *look)
        .or_else(|| Some(Look::Pixels(word.parse().ok()?)))
}

/// Width and position from a picture title. Any other title is only a title.
fn look(title: &str) -> (Option<Width>, bool) {
    let Some(words) = title
        .split([' ', ','])
        .filter(|word| !word.is_empty())
        .map(look_word)
        .collect::<Option<Vec<_>>>()
    else {
        return (None, false);
    };
    let width = words.iter().find_map(|word| word.width());
    (width, words.contains(&Look::Centered))
}

/// The file and the comma-separated words behind it, if the line is a picture note like `[Picture: cookies.jpg, small]`
fn note(line: &str) -> Option<&str> {
    let (label, rest) = line
        .trim()
        .strip_prefix('[')?
        .strip_suffix(']')?
        .split_once(':')?;
    let rest = rest.trim();
    (matches!(label.trim().to_lowercase().as_str(), "picture" | "bild")
        && !rest.is_empty()
        && !rest.starts_with(','))
    .then_some(rest)
}

pub fn is_note(line: &str) -> bool {
    note(line).is_some()
}

/// Picture notes that stand inside other text, where `import` cannot replace them
pub fn notes_inside(text: &str) -> Vec<String> {
    let notes = text.match_indices(']').filter_map(|(end, _)| {
        let found = &text[text[..end].rfind('[')?..=end];
        is_note(found).then(|| found.split_whitespace().collect::<Vec<_>>().join(" "))
    });
    notes.map(|note| format!("the picture note \"{note}\" is inside other text and stays there as words. It needs a line of its own. Correct the text file and import it again into a new folder.")).collect()
}

/// Lines like "[PS]: Danke!" that Markdown reads as the address of a link, although no link uses them.
/// `original` is the same text before `place_pictures`, which can remove the only use.
pub fn unused_links(markdown: &str, original: &str) -> Vec<String> {
    let links = parser(markdown);
    let mut unused: Vec<_> = links
        .reference_definitions()
        .iter()
        .map(|(name, link)| (link.span.clone(), name.to_lowercase()))
        .collect();
    for event in links.chain(parser(original)) {
        if let Event::Start(Tag::Link { id, .. } | Tag::Image { id, .. }) = event {
            unused.retain(|(_, name)| *name != id.to_lowercase());
        }
    }
    unused.sort_by_key(|(span, _)| span.start);
    unused
        .into_iter()
        .map(|(span, _)| format!("\"{}\" is the address of a link in Markdown, but no link uses it, so it is not in the letter. If it is text, write \\ before the first [ and import the file again into a new folder.", markdown[span].trim()))
        .collect()
}

/// Splits a note into the file and the words behind it. A comma can also be part of the file name.
fn split_note<'a>(rest: &'a str, names: &[String]) -> (&'a str, Vec<&'a str>) {
    let clean = |file: &'a str| file.trim().trim_matches(['"', '„', '“', '”']);
    let is_file = |file: &str| {
        let name = file.to_lowercase();
        [
            ".jpg", ".jpeg", ".png", ".webp", ".gif", ".svg", ".heic", ".heif",
        ]
        .iter()
        .any(|ending| name.ends_with(ending))
    };
    let known = |part: &str| {
        part.split_whitespace()
            .all(|word| look_word(word).is_some())
    };
    let cuts: Vec<(&str, &str)> = std::iter::once((rest, ""))
        .chain(
            rest.rmatch_indices(',')
                .map(|(i, comma)| (&rest[..i], rest[i..].trim_start_matches(comma))),
        )
        .collect();
    let (file, words) = cuts
        .iter()
        .find(|(file, _)| supplied(clean(file), names).is_some())
        .or_else(|| cuts.iter().find(|(file, _)| is_file(clean(file))))
        // Without a file ending, only words that are known are not part of the name.
        .or_else(|| cuts.iter().rfind(|(_, words)| words.split(',').all(known)))
        .unwrap_or(&cuts[0]);
    (
        clean(file),
        words
            .split([' ', ','])
            .filter(|word| !word.is_empty())
            .collect(),
    )
}

/// The supplied picture that a text means. The letter may differ in upper case, the folder or a missing file ending.
fn supplied<'a>(file: &str, names: &'a [String]) -> Option<&'a String> {
    // macOS can store "ä" as two characters.
    let same = |name: &str| name.nfc().collect::<String>().to_lowercase();
    let wanted = same(file.rsplit(['/', '\\']).next().unwrap_or(file));
    names.iter().find(|name| same(name) == wanted).or_else(|| {
        let mut found = names.iter().filter(|name| {
            same(name)
                .rsplit_once('.')
                .is_some_and(|(stem, _)| stem == wanted)
        });
        found.next().filter(|_| found.next().is_none())
    })
}

/// A picture as Markdown
pub fn picture(file: &str, alt: &str, title: &str) -> String {
    let file = if file.contains([' ', '(', ')']) {
        format!("<{file}>")
    } else {
        file.into()
    };
    let title = if title.is_empty() {
        String::new()
    } else {
        format!(" \"{}\"", title.replace('"', "\\\""))
    };
    format!("![{}]({file}{title})", escape(alt).replace('\n', " "))
}

/// A heading as Markdown. `title` is already escaped.
pub fn heading(level: usize, title: &str) -> String {
    // Markdown leaves out a "#" at the end of a heading.
    let start = title.trim_end_matches('#');
    let end = &title[start.len()..];
    let escape = if !end.is_empty() && start.ends_with(' ') {
        "\\"
    } else {
        ""
    };
    format!("{} {start}{escape}{end}", "#".repeat(level))
}

/// The Markdown for a line that is a picture note, and warnings. Without a size or position the picture is medium and centered.
/// A picture that was not supplied keeps its name, so that `build` stops there.
pub fn note_picture(line: &str, names: &[String], warnings: &mut Vec<String>) -> Option<String> {
    let (file, words) = split_note(note(line)?, names);
    let (mut known, mut unknown) = (Vec::new(), Vec::new());
    for word in words {
        match look_word(word) {
            Some(look) => known.push(look),
            None => unknown.push(word),
        }
    }
    let title = note_look(&known);
    if !unknown.is_empty() {
        warnings.push(format!(
            "the picture note \"{}\" has an unknown size or position: \"{}\". The picture is now \"{title}\". Allowed are small (klein), medium (mittel), full (groß), a width up to {WIDEST}, centered (zentriert) and left (links). Correct it in content.md.",
            line.trim(),
            unknown.join(" ")
        ));
    }
    let name = supplied(file, names).map_or_else(
        || file.rsplit(['/', '\\']).next().unwrap_or(file),
        String::as_str,
    );
    Some(picture(&format!("images/{name}"), "", &title))
}

/// The picture title for the known words of a note
fn note_look(words: &[Look]) -> String {
    let size = words.iter().find(|word| word.width().is_some());
    let position = if words.contains(&Look::Left) {
        ""
    } else {
        " centered"
    };
    format!("{}{position}", size.unwrap_or(&Look::Medium).name())
}

/// Replaces the picture notes in a Markdown file and corrects the paths of the supplied pictures.
pub fn place_pictures(markdown: &str, names: &[String], warnings: &mut Vec<String>) -> String {
    correct_paths(&replace_notes(markdown, names, warnings), names)
}

fn replace_notes(markdown: &str, names: &[String], warnings: &mut Vec<String>) -> String {
    let mut lines: Vec<String> = Vec::new();
    for line in markdown.split('\n') {
        // Some programs write \[ instead of [.
        let Some(picture) = note_picture(&line.replace('\\', ""), names, warnings) else {
            lines.push(line.into());
            continue;
        };
        // The paragraph ends before the picture, so it needs no line break.
        if let Some(last) = lines.last_mut().filter(|last| last.ends_with('\\')) {
            last.pop();
        }
        lines.extend([String::new(), picture, String::new()]);
    }
    lines.join("\n")
}

fn correct_paths(markdown: &str, names: &[String]) -> String {
    let mut events = parser(markdown).into_offset_iter();
    let mut changes = Vec::new();
    while let Some((event, range)) = events.next() {
        let Event::Start(Tag::Image {
            dest_url, title, ..
        }) = event
        else {
            continue;
        };
        let mut inner = events.by_ref().map(|(event, _)| event).peekable();
        let alt = plain_inlines(&inlines(None, &mut inner));
        if let Some(name) = supplied(&dest_url.replace("%20", " "), names) {
            changes.push((range, picture(&format!("images/{name}"), &alt, &title)));
        }
    }
    let mut out = markdown.to_string();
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
    }) && inlines
        .iter()
        .any(|inline| matches!(inline, Inline::Image { centered: true, .. }))
}

/// True for an event that ends the text before it, which can happen inside a list item
fn starts_block(event: &Event) -> bool {
    matches!(
        event,
        Event::Rule
            | Event::Start(
                Tag::Heading { .. }
                    | Tag::Paragraph
                    | Tag::CodeBlock(_)
                    | Tag::HtmlBlock
                    | Tag::BlockQuote(_)
                    | Tag::List(_)
            )
    )
}

/// Reads blocks up to the end tag of the parent, which it consumes.
fn blocks<'a, I: Iterator<Item = Event<'a>>>(events: &mut Peekable<I>) -> Vec<Block> {
    let mut out = Vec::new();
    while let Some(event) = events.next() {
        match event {
            Event::End(_) => break,
            Event::Rule => out.push(Block::Rule),
            event if starts_block(&event) => out.push(block(event, events)),
            // The text of a tight list item has no paragraph around it.
            event => out.push(Block::Paragraph(inlines(Some(event), events))),
        }
    }
    out
}

/// The block that starts with this event
fn block<'a, I: Iterator<Item = Event<'a>>>(start: Event, events: &mut Peekable<I>) -> Block {
    match start {
        Event::Start(Tag::Heading { level, .. }) => {
            Block::Heading(level as u8, inlines(None, events))
        }
        Event::Start(Tag::BlockQuote(_)) => Block::Quote(blocks(events)),
        Event::Start(Tag::List(start)) => Block::List {
            start,
            items: items(events),
        },
        _ => Block::Paragraph(inlines(None, events)),
    }
}

fn items<'a, I: Iterator<Item = Event<'a>>>(events: &mut Peekable<I>) -> Vec<Vec<Block>> {
    let mut out = Vec::new();
    while let Some(Event::Start(Tag::Item)) = events.next() {
        out.push(blocks(events));
    }
    out
}

/// Reads inline content that starts with `first`. Consumes the end tag of its parent, but not the end of a list item or the
/// start of a block in it, because `blocks` has to see them.
fn inlines<'a, I: Iterator<Item = Event<'a>>>(
    first: Option<Event<'a>>,
    events: &mut Peekable<I>,
) -> Vec<Inline> {
    let mut out = Vec::new();
    let next = |events: &mut Peekable<I>| {
        events.next_if(|event| !starts_block(event) && *event != Event::End(TagEnd::Item))
    };
    let mut event = first.or_else(|| next(events));
    while let Some(now) = event {
        if let Event::End(_) = now {
            break;
        }
        for inline in inline(now, events) {
            push(&mut out, inline);
        }
        event = next(events);
    }
    out
}

fn inline<'a, I: Iterator<Item = Event<'a>>>(
    event: Event<'a>,
    events: &mut Peekable<I>,
) -> Vec<Inline> {
    vec![match event {
        Event::Text(text) | Event::Code(text) | Event::Html(text) | Event::InlineHtml(text) => {
            Inline::Text(text.to_string())
        }
        Event::SoftBreak => Inline::Text(" ".into()),
        Event::HardBreak => Inline::Break,
        Event::Start(tag) => return tagged(tag, inlines(None, events)),
        _ => return vec![],
    }]
}

fn tagged(tag: Tag, inner: Vec<Inline>) -> Vec<Inline> {
    vec![match tag {
        Tag::Strong => Inline::Strong(inner),
        Tag::Emphasis => Inline::Emphasis(inner),
        Tag::Link { dest_url, .. } => Inline::Link(dest_url.to_string(), inner),
        Tag::Image {
            dest_url, title, ..
        } => {
            let (width, centered) = look(&title);
            Inline::Image {
                file: dest_url.to_string(),
                alt: plain_inlines(&inner),
                width,
                centered,
            }
        }
        _ => return inner,
    }]
}

fn push(out: &mut Vec<Inline>, inline: Inline) {
    match (out.last_mut(), inline) {
        (Some(Inline::Text(last)), Inline::Text(text)) => last.push_str(&text),
        (_, inline) => out.push(inline),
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
                Inline::Strong(inner) | Inline::Emphasis(inner) | Inline::Link(_, inner) => {
                    inline(inner, out)
                }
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

/// The words that must stay the same from the original to the finished letter
pub fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(String::from).collect()
}

/// Plain text as Markdown that keeps its line breaks
pub fn escape_lines(text: &str) -> String {
    escape(text).replace('\n', "\\\n")
}

/// Makes plain text safe to stand in Markdown, so that "1. Advent" does not become a list.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let entity = c == '&'
            && chars
                .peek()
                .is_some_and(|next| next.is_alphanumeric() || *next == '#');
        if entity || matches!(c, '\\' | '*' | '_' | '`' | '[' | ']' | '<') {
            out.push('\\');
        }
        out.push(c);
    }
    out.split('\n')
        .map(escape_line)
        .collect::<Vec<_>>()
        .join("\n")
}

fn escape_line(line: &str) -> String {
    let line = line.trim_start();
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && line[digits..].starts_with(['.', ')']) {
        return format!("{}\\{}", &line[..digits], &line[digits..]);
    }
    if line.starts_with(['#', '-', '+', '>', '=', '~']) {
        format!("\\{line}")
    } else {
        line.to_string()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn escaped_text_reads_back_unchanged() {
        for text in [
            "1. Advent",
            "- ein Strich",
            "5 * 3 < 20 & [x] _y_",
            "# kein Titel",
            "a\\b",
            "2024) x",
            "===",
            "&amp;",
        ] {
            assert_eq!(plain(&parse(&escape(text)), false), text);
        }
    }

    #[test]
    fn reads_lists_inside_lists() {
        let blocks = parse("- one\n  - two\n- three\n\nend **bold**");
        assert_eq!(plain(&blocks, true), "- one\n- two\n- three\n\nend bold");
        let Block::List { items, .. } = &blocks[0] else {
            panic!()
        };
        assert_eq!(items.len(), 2);
        assert!(matches!(items[0][1], Block::List { .. }));
    }

    #[test]
    fn reads_a_picture_with_a_width() {
        assert_eq!(
            pictures(&parse("![Name](images/a.png \"170\")")),
            ["images/a.png"]
        );
        assert_eq!(look("170"), (Some(Width::Pixels(170)), false));
        assert_eq!(look("full centered"), (Some(Width::Share(1.0)), true));
        assert_eq!(look("My small dog"), (None, false));
    }

    #[test]
    fn reads_picture_notes() {
        let names = ["cookies.jpg", "Anna, Paul.jpg"].map(String::from);
        let read = |line| {
            let mut warnings = Vec::new();
            (
                note_picture(line, &names, &mut warnings).unwrap_or_default(),
                warnings.len(),
            )
        };
        let is = |file: &str, title: &str, warnings| (picture(file, "", title), warnings);
        assert_eq!(
            read("[Picture: cookies.jpg]"),
            is("images/cookies.jpg", "medium centered", 0)
        );
        assert_eq!(
            read("[Picture: cookies, 380]"),
            is("images/cookies.jpg", "380 centered", 0)
        );
        assert_eq!(
            read(" [bild: Anna, Paul.jpg, klein, links] "),
            is("images/Anna, Paul.jpg", "small", 0)
        );
        assert_eq!(
            read("[Bild: Anna, Paul]"),
            is("images/Anna, Paul.jpg", "medium centered", 0)
        );
        // Not supplied
        assert_eq!(
            read("[Picture: one, two.jpg, small]"),
            is("images/one, two.jpg", "small centered", 0)
        );
        assert_eq!(
            read("[Picture: one, two, small]"),
            is("images/one, two", "small centered", 0)
        );
        // Unknown words
        assert_eq!(
            read("[Picture: cookies.jpg, smal]"),
            is("images/cookies.jpg", "medium centered", 1)
        );
        assert_eq!(
            read("[Picture: cookies, left, smal]"),
            is("images/cookies.jpg", "medium", 1)
        );
        assert_eq!(
            read("[Picture: missing.jpg, smal]"),
            is("images/missing.jpg", "medium centered", 1)
        );
        for text in ["[Foto: Anna Müller]", "See [Picture: a.jpg]", "[Picture: ]"] {
            assert!(!is_note(text));
        }
    }

    #[test]
    fn finds_notes_inside_text() {
        let found = notes_inside("a [1] First [Picture: cookies.jpg] second. [Foto: Anna] ]");
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("\"[Picture: cookies.jpg]\""));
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
            place_pictures(
                "one\\\n\\[Picture: my cookies\\]\ntwo ![*Our* cat](pics/my%20cookies.jpg \"380\") and ![](other.jpg)",
                &names,
                &mut Vec::new()
            ),
            "one\n\n![](<images/my cookies.jpg> \"medium centered\")\n\ntwo ![Our cat](<images/my cookies.jpg> \"380\") and ![](other.jpg)"
        );
    }

    fn text(text: &str) -> Inline {
        Inline::Text(text.into())
    }

    #[test]
    fn reads_every_kind_of_block() {
        let blocks = parse(
            "## Title\n\none\ntwo\\\nthree\n\n> quoted\n\n***\n\n    code\n\n<div>\nhtml\n</div>\n\n3. first\n4. second",
        );
        assert_eq!(blocks[0], Block::Heading(2, vec![text("Title")]));
        assert_eq!(
            blocks[1],
            Block::Paragraph(vec![text("one two"), Inline::Break, text("three")])
        );
        assert_eq!(
            blocks[2],
            Block::Quote(vec![Block::Paragraph(vec![text("quoted")])])
        );
        assert_eq!(blocks[3], Block::Rule);
        assert_eq!(blocks[4], Block::Paragraph(vec![text("code\n")]));
        assert_eq!(
            blocks[5],
            Block::Paragraph(vec![text("<div>\nhtml\n</div>\n")])
        );
        assert_eq!(
            blocks[6],
            Block::List {
                start: Some(3),
                items: vec![
                    vec![Block::Paragraph(vec![text("first")])],
                    vec![Block::Paragraph(vec![text("second")])],
                ],
            }
        );
        assert_eq!(blocks.len(), 7);
    }

    #[test]
    fn reads_every_kind_of_inline() {
        assert_eq!(
            parse("a **b *c*** [d `e`](https://f.de) ![g *h*](i.jpg \"small\")"),
            [Block::Paragraph(vec![
                text("a "),
                Inline::Strong(vec![text("b "), Inline::Emphasis(vec![text("c")])]),
                text(" "),
                Inline::Link("https://f.de".into(), vec![text("d e")]),
                text(" "),
                Inline::Image {
                    file: "i.jpg".into(),
                    alt: "g h".into(),
                    width: Some(Width::Share(0.35)),
                    centered: false,
                },
            ])]
        );
    }

    #[test]
    fn reads_formatted_text_in_a_list() {
        let Block::List { items, .. } = &parse("- **a** b\n- c\n\n  d")[0] else {
            panic!()
        };
        assert_eq!(
            items[0],
            [Block::Paragraph(vec![
                Inline::Strong(vec![text("a")]),
                text(" b")
            ])]
        );
        assert_eq!(
            items[1],
            [
                Block::Paragraph(vec![text("c")]),
                Block::Paragraph(vec![text("d")])
            ]
        );
    }

    #[test]
    fn writes_plain_text() {
        let blocks = parse(
            "# A\n\n> b\n\n***\n\n3. c\n4. d\n\n**[site](https://e.de)** and [https://f.de](https://f.de) and [g@h.de](mailto:g@h.de)",
        );
        assert_eq!(
            plain(&blocks, true),
            "A\n\nb\n\n3. c\n4. d\n\nsite and https://f.de and g@h.de (https://e.de)"
        );
        assert_eq!(
            plain(&blocks, false),
            "A\n\nb\n\nc\nd\n\nsite and https://f.de and g@h.de"
        );
    }

    #[test]
    fn finds_pictures_everywhere() {
        let blocks = parse(
            "# ![](a.jpg)\n\n> ![](b.jpg)\n\n- ![](c.jpg)\n\n***\n\n**![](d.jpg)** [![](e.jpg)](f)",
        );
        assert_eq!(
            pictures(&blocks),
            ["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"]
        );
    }

    #[test]
    fn knows_a_centered_picture() {
        let is = |markdown: &str| {
            let Block::Paragraph(inlines) = &parse(markdown)[0] else {
                panic!()
            };
            centered(inlines)
        };
        assert!(is("![](a.jpg \"centered\")"));
        assert!(is("![](a.jpg \"centered\") ![](b.jpg)\\\n![](c.jpg)"));
        assert!(!is("![](a.jpg)"));
        assert!(!is("text ![](a.jpg \"centered\")"));
        assert!(!is("**text** ![](a.jpg \"centered\")"));
        assert!(!is("text"));
    }

    #[test]
    fn knows_the_words_for_sizes() {
        for (words, size) in [
            ("small klein", "small"),
            ("medium mittel", "medium"),
            ("full large voll groß", "full"),
            ("centered centred center zentriert mitte", "centered"),
            ("left links", "left"),
        ] {
            for word in words.split(' ') {
                assert_eq!(look_word(word).map(Look::name).as_deref(), Some(size));
            }
        }
        assert_eq!(look_word("0"), None);
        assert_eq!(look_word("1").map(Look::name).as_deref(), Some("1"));
        assert_eq!(look("medium"), (Some(Width::Share(2.0 / 3.0)), false));
    }

    #[test]
    fn keeps_the_line_break_in_a_picture_description() {
        assert_eq!(
            place_pictures("![one\ntwo `x`](a.jpg)", &["a.jpg".into()], &mut vec![]),
            "![one two x](images/a.jpg)"
        );
        assert_eq!(
            picture("a.jpg", "", "say \"x\""),
            "![](a.jpg \"say \\\"x\\\"\")"
        );
    }

    #[test]
    fn keeps_text_between_lines_of_dashes() {
        let read = plain(&parse("one\n\n---\ntwo\n---\n\nthree"), false);
        assert_eq!(read, "one\n\ntwo\n\nthree");
    }

    #[test]
    fn finds_links_that_nothing_uses() {
        let markdown =
            "[x][Web] ![y][pic]\n\n[PS]: Danke!\n[web]: https://a.de\n[pic]: a.jpg\n[b]: c";
        let found = unused_links(markdown, "");
        assert_eq!(found.len(), 2);
        assert!(found[0].starts_with("\"[PS]: Danke!\" is"), "{found:?}");
        assert!(found[1].starts_with("\"[b]: c\" is"));
    }

    #[test]
    fn leaves_a_note_inside_html_as_text() {
        let placed = place_pictures("<!-- todo\n\n[Bild: a]", &["a.jpg".into()], &mut vec![]);
        assert!(plain(&parse(&placed), false).contains("a.jpg"));
    }

    #[test]
    fn keeps_a_hash_at_the_end_of_a_heading() {
        for (title, markdown) in [
            ("a #", "## a \\#"),
            ("a ##", "## a \\##"),
            ("a#", "## a#"),
            ("#", "## \\#"),
            ("a", "## a"),
        ] {
            assert_eq!(heading(2, &escape(title)), markdown);
            assert_eq!(plain(&parse(markdown), false), title);
        }
    }

    #[test]
    fn escapes_only_what_markdown_would_read() {
        assert_eq!(escape("a & b, &amp; &#38; &"), "a & b, \\&amp; \\&#38; &");
        assert_eq!(escape(".5 and 1.5\n2) x"), ".5 and 1.5\n2\\) x");
    }

    proptest! {
        #[test]
        fn every_line_reads_back_unchanged(line in "[ -~äöüß„“–\t]{0,40}") {
            let read = plain(&parse(&escape(line.trim())), false);
            prop_assert_eq!(words(&read), words(&line));
        }

        #[test]
        // Without "<", because a picture note inside raw HTML stays as text.
        fn placing_pictures_changes_no_word(markdown in "([ -;=-\\[\\]-~äö\n]|\\[Bild: a\\]\n|!\\[x\\]\\(a.jpg\\)|\n\n){0,25}") {
            let names = ["a.jpg".to_string()];
            let without_notes: Vec<&str> = markdown.split('\n').map(|line| {
                if is_note(line) { "\n" } else { line }
            }).collect();
            let placed = plain(&parse(&place_pictures(&markdown, &names, &mut vec![])), false);
            prop_assert_eq!(words(&placed), words(&plain(&parse(&without_notes.join("\n")), false)));
        }
    }
}
