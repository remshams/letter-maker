//! letter.json says what to make, theme/theme.json says how it looks.
use std::{fs, path::Path};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Output {
    Email,
    Html,
    Pdf,
    Markdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Layout {
    Top,
    TopBottom,
    Side,
}

impl Layout {
    pub fn slots(self) -> &'static [&'static str] {
        match self {
            Layout::Top => &["top"],
            Layout::TopBottom => &["top", "bottom"],
            Layout::Side => &["side"],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Letter {
    pub subject: String,
    /// The language of the text, such as "de" or "en"
    pub language: String,
    pub outputs: Vec<Output>,
    pub layout: Layout,
    #[serde(default)]
    pub attach_pdf: bool,
    /// The PDF text shrinks a little to fit on this many pages
    #[serde(default = "one")]
    pub max_pages: usize,
    /// Only true when the user asked for other words than in the original
    #[serde(default)]
    pub allow_text_changes: bool,
}

fn one() -> usize {
    1
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    pub colors: Colors,
    pub font: Font,
    #[serde(default)]
    pub images: Slots,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Colors {
    /// Around the letter
    pub page: String,
    /// Behind the text
    pub paper: String,
    pub text: String,
    pub heading: String,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Font {
    Serif,
    Sans,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slots {
    pub top: Option<Slot>,
    pub bottom: Option<Slot>,
    pub side: Option<Slot>,
}

impl Slots {
    pub fn get(&self, name: &str) -> Option<&Slot> {
        match name {
            "top" => self.top.as_ref(),
            "bottom" => self.bottom.as_ref(),
            _ => self.side.as_ref(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slot {
    pub file: String,
    #[serde(default)]
    pub alt: String,
    /// Width divided by height. The picture is cropped to it.
    pub ratio: Option<f64>,
    /// The point that stays in the crop, from [0, 0] at the top left to [1, 1] at the bottom right
    #[serde(default = "center")]
    pub focus: [f64; 2],
}

fn center() -> [f64; 2] {
    [0.5, 0.5]
}

pub fn read<T: DeserializeOwned>(path: &Path) -> Result<T> {
    serde_json::from_str(&read_text(path)?)
        .with_context(|| format!("{} is not valid", path.display()))
}

pub fn read_text(path: &Path) -> Result<String> {
    let text =
        fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    // Some Windows programs write an invisible mark at the start.
    Ok(text.trim_start_matches('\u{feff}').into())
}

impl Theme {
    pub fn check(&self) -> Result<()> {
        let Colors {
            page,
            paper,
            text,
            heading,
        } = &self.colors;
        for (name, color) in [
            ("page", page),
            ("paper", paper),
            ("text", text),
            ("heading", heading),
        ] {
            if color.len() != 7
                || !color.starts_with('#')
                || !color[1..].bytes().all(|b| b.is_ascii_hexdigit())
            {
                bail!(
                    "the color \"{name}\" in theme.json is \"{color}\", but it has to look like \"#1a2b3c\""
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_defaults() {
        let letter: Letter = serde_json::from_str(
            r#"{"subject": "", "language": "de", "outputs": [], "layout": "top"}"#,
        )
        .unwrap();
        assert_eq!(letter.max_pages, 1);
        assert!(!letter.attach_pdf && !letter.allow_text_changes);
        let slot: Slot = serde_json::from_str(r#"{"file": "a.png"}"#).unwrap();
        assert_eq!((slot.focus, slot.ratio), ([0.5, 0.5], None));
    }

    #[test]
    fn knows_the_pictures_of_a_layout() {
        assert_eq!(Layout::Top.slots(), ["top"]);
        assert_eq!(Layout::TopBottom.slots(), ["top", "bottom"]);
        assert_eq!(Layout::Side.slots(), ["side"]);
        let slots: Slots = serde_json::from_str(
            r#"{"top": {"file": "t"}, "bottom": {"file": "b"}, "side": {"file": "s"}}"#,
        )
        .unwrap();
        for (name, file) in [("top", "t"), ("bottom", "b"), ("side", "s")] {
            assert_eq!(slots.get(name).unwrap().file, file);
        }
        assert!(Slots::default().get("top").is_none());
    }

    #[test]
    fn accepts_only_colors_with_six_digits() {
        let theme = |heading: &str| -> Theme {
            serde_json::from_value(serde_json::json!({
                "colors": {"page": "#000000", "paper": "#ffffff", "text": "#09afAF", "heading": heading},
                "font": "sans"
            }))
            .unwrap()
        };
        assert!(theme("#1a2b3c").check().is_ok());
        for color in [
            "",
            "#fff",
            "#1a2b3c4d",
            "1a2b3c4",
            "#1a2b3g",
            "#\u{fc}\u{fc}\u{fc}",
        ] {
            let error = theme(color).check().unwrap_err().to_string();
            let start = format!("the color \"heading\" in theme.json is \"{color}\"");
            assert!(error.starts_with(&start), "{error}");
        }
    }
}
