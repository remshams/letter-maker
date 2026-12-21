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
    let text =
        fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("{} is not valid", path.display()))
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
