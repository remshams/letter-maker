//! Compares the finished letter with the original and looks for things that go wrong unnoticed.
use crate::{
    build::fonts::FONTS,
    config::{Color, Theme},
    text::words,
};

/// The places where the words differ, with a few words around them. Empty when nothing changed.
pub fn changes(original: &str, now: &str) -> Vec<String> {
    let (original, now) = (words(original), words(now));
    similar::capture_diff_slices(similar::Algorithm::Myers, &original, &now)
        .into_iter()
        .filter(|part| part.tag() != similar::DiffTag::Equal)
        .map(|part| {
            let (old, new) = (part.old_range(), part.new_range());
            let before = original[old.start.saturating_sub(3)..old.start].join(" ");
            let place = if before.is_empty() {
                "at the start".into()
            } else {
                format!("after \"{before}\"")
            };
            format!(
                "{place}: original \"{}\", now \"{}\"",
                original[old].join(" "),
                now[new].join(" ")
            )
        })
        .collect()
}

fn light(color: &Color) -> f64 {
    let [red, green, blue] = color.rgb().map(|part| {
        let value = part as f64 / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

/// How well a color can be read on another, from 1 to 21. Text needs 4.5.
pub fn contrast(a: &Color, b: &Color) -> f64 {
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

pub fn unreadable(theme: &Theme) -> Vec<String> {
    let colors = &theme.colors;
    [
        ("text", &colors.text, 4.5),
        ("heading", &colors.heading, 3.0),
    ]
    .into_iter()
    .filter_map(|(name, color, least)| {
        let contrast = contrast(color, &colors.paper);
        (contrast < least).then(|| {
            format!(
                "the {name} color {color} is hard to read on {}: contrast {}, needs {least}",
                colors.paper,
                // Rounded down, so that it never looks like enough
                (contrast * 100.0).floor() / 100.0
            )
        })
    })
    .collect()
}

const BIG_MAIL: usize = 5_000_000;

pub fn email(subject: &str, size: usize) -> Vec<String> {
    let mut warnings = Vec::new();
    if subject.trim().is_empty() {
        warnings.push("the email has no subject. Set it in letter.json.".into());
    }
    if size > BIG_MAIL {
        warnings.push(format!(
            "the email has {} MB. Some mail servers reject big mails.",
            size / 1_000_000
        ));
    }
    warnings
}

pub fn characters(text: &str) -> Option<String> {
    let missing: String = missing_characters(text).into_iter().collect();
    (!missing.is_empty()).then(|| format!("the PDF fonts do not have these characters: {missing}"))
}

/// Characters that the PDF would show as empty boxes, such as emojis.
fn missing_characters(text: &str) -> Vec<char> {
    let mut fonts = resvg::usvg::fontdb::Database::new();
    fonts.load_font_data(FONTS[0].to_vec());
    fonts.load_font_data(FONTS[4].to_vec());
    let ids: Vec<_> = fonts.faces().map(|face| face.id).collect();
    let mut missing: Vec<char> = text
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .filter(|c| {
            !ids.iter().any(|id| {
                fonts
                    .with_face_data(*id, |data, index| {
                        ttf_parser::Face::parse(data, index)
                            .is_ok_and(|face| face.glyph_index(*c).is_some())
                    })
                    .unwrap_or(false)
            })
        })
        .collect();
    missing.sort();
    missing.dedup();
    missing
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn finds_a_changed_word() {
        assert!(changes("Wir danken  Ihnen\nsehr", "Wir danken Ihnen sehr").is_empty());
        assert_eq!(
            changes("Wir danken Ihnen sehr", "Wir danken Euch sehr"),
            ["after \"Wir danken\": original \"Ihnen\", now \"Euch\""]
        );
        assert_eq!(changes("a b", "a b c").len(), 1);
    }

    fn between(a: &str, b: &str) -> f64 {
        let color = |text: &str| Color::try_from(text.to_string()).unwrap();
        contrast(&color(a), &color(b))
    }

    #[test]
    fn knows_black_on_white() {
        assert!((between("#000000", "#ffffff") - 21.0).abs() < 0.01);
    }

    #[test]
    fn finds_emojis() {
        assert_eq!(characters("Grüße"), None);
        assert_eq!(missing_characters("Grüße „hier“\n\u{7} 🎄 🎄"), ['🎄']);
    }

    #[test]
    fn describes_each_change() {
        let now = |now: &str| changes("a b c d e f", now);
        assert_eq!(
            now("x b c d e f"),
            ["at the start: original \"a\", now \"x\""]
        );
        assert_eq!(
            now("a b c d f"),
            ["after \"b c d\": original \"e\", now \"\""]
        );
        assert_eq!(
            now("a b x y c d e f z"),
            [
                "after \"a b\": original \"\", now \"x y\"",
                "after \"d e f\": original \"\", now \"z\""
            ]
        );
        assert_eq!(changes("", "a"), ["at the start: original \"\", now \"a\""]);
        assert!(changes("", "").is_empty());
    }

    #[test]
    fn warns_about_colors_that_are_hard_to_read() {
        let theme = |text: &str, heading: &str| -> Theme {
            serde_json::from_value(serde_json::json!({
                "colors": {"page": "#000000", "paper": "#ffffff", "text": text, "heading": heading},
                "font": "sans"
            }))
            .unwrap()
        };
        assert!(unreadable(&theme("#767676", "#949494")).is_empty());
        assert_eq!(
            unreadable(&theme("#777777", "#959595")),
            [
                "the text color #777777 is hard to read on #ffffff: contrast 4.47, needs 4.5",
                "the heading color #959595 is hard to read on #ffffff: contrast 2.99, needs 3"
            ]
        );
        assert!((between("#0a0b0c", "#ffffff") - 19.6).abs() < 0.1);
    }

    #[test]
    fn warns_about_a_missing_subject_and_a_big_email() {
        assert!(email("Hi", 5_000_000).is_empty());
        assert_eq!(
            email(" ", 6_999_999),
            [
                "the email has no subject. Set it in letter.json.",
                "the email has 6 MB. Some mail servers reject big mails."
            ]
        );
    }

    proptest! {
        #[test]
        fn notices_every_change(a in "([a-c] ){0,8}", b in "([a-c] ){0,8}") {
            prop_assert_eq!(changes(&a, &b).is_empty(), words(&a) == words(&b));
        }
    }
}
