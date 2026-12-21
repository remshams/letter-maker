//! The text of a letter as blocks, read from Markdown. Every output is made from these blocks.
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

#[derive(Debug, Clone, PartialEq)]
pub enum Inline {
    Text(String),
    Break,
    Strong(Vec<Inline>),
    Emphasis(Vec<Inline>),
    Link(String, Vec<Inline>),
    /// `width` is in email pixels and comes from the title: `![Signature](images/name.png "170")`
    Image { file: String, alt: String, width: Option<u32> },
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
    let events: Vec<Event> = Parser::new_ext(markdown, Options::ENABLE_YAML_STYLE_METADATA_BLOCKS).collect();
    blocks(&mut events.into_iter().peekable())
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
                out.push(Inline::Image { file: dest_url.to_string(), alt, width: title.trim().parse().ok() });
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

/// Every picture that stands in the text.
pub fn pictures(blocks: &[Block]) -> Vec<(String, Option<u32>)> {
    fn inline(inlines: &[Inline], out: &mut Vec<(String, Option<u32>)>) {
        for item in inlines {
            match item {
                Inline::Image { file, width, .. } => out.push((file.clone(), *width)),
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
        assert_eq!(pictures(&parse("![Name](images/a.png \"170\")")), [("images/a.png".to_string(), Some(170))]);
    }
}
