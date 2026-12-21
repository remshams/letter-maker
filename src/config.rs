//! letter.json says what to make, theme/theme.json says how it looks.
use std::{fs, num::NonZeroUsize, path::Path, str::FromStr};

use anyhow::{Context, Result};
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
    pub fn slots(self) -> &'static [Slot] {
        match self {
            Layout::Top => &[Slot::Top],
            Layout::TopBottom => &[Slot::Top, Slot::Bottom],
            Layout::Side => &[Slot::Side],
        }
    }
}

/// One place for artwork in a layout
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Slot {
    Top,
    Bottom,
    Side,
}

impl Slot {
    /// The name in theme.json and of the picture files
    pub fn name(self) -> &'static str {
        match self {
            Slot::Top => "top",
            Slot::Bottom => "bottom",
            Slot::Side => "side",
        }
    }
}

/// A language code such as "de" or "en-GB"
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Language(String);

impl TryFrom<String> for Language {
    type Error = String;

    fn try_from(code: String) -> Result<Self, String> {
        let mut parts = code.split('-');
        let language = parts.next().unwrap_or_default();
        let is_language =
            (2..=3).contains(&language.len()) && language.bytes().all(|b| b.is_ascii_alphabetic());
        let is_part = |part: &str| {
            (1..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
        };
        if !is_language || !parts.all(is_part) {
            return Err(format!(
                "the language \"{code}\" has to be a code such as \"de\" or \"en-GB\""
            ));
        }
        Ok(Language(code))
    }
}

impl Language {
    /// The whole code, such as "en-GB"
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Only the language, such as "en" for "en-GB"
    pub fn without_region(&self) -> &str {
        self.0.split('-').next().unwrap_or_default()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Letter {
    pub subject: String,
    /// The language of the text, such as "de" or "en"
    pub language: Language,
    pub outputs: Vec<Output>,
    pub layout: Layout,
    #[serde(default)]
    pub attach_pdf: bool,
    /// The PDF text shrinks a little to fit on this many pages
    #[serde(default = "one", deserialize_with = "at_least_one")]
    pub max_pages: NonZeroUsize,
    /// Only true when the user asked for other words than in the original
    #[serde(default)]
    pub allow_text_changes: bool,
}

fn one() -> NonZeroUsize {
    NonZeroUsize::MIN
}

fn at_least_one<'de, D: serde::Deserializer<'de>>(pages: D) -> Result<NonZeroUsize, D::Error> {
    NonZeroUsize::new(usize::deserialize(pages)?)
        .ok_or_else(|| serde::de::Error::custom("max_pages is 0, but it has to be 1 or more"))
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
#[serde(try_from = "Hex")]
pub struct Colors {
    /// Around the letter
    pub page: Color,
    /// Behind the text
    pub paper: Color,
    pub text: Color,
    pub heading: Color,
}

/// The colors as theme.json writes them
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Hex {
    page: String,
    paper: String,
    text: String,
    heading: String,
}

impl TryFrom<Hex> for Colors {
    type Error = String;

    fn try_from(hex: Hex) -> Result<Self, String> {
        let color = |name: &str, text: &str| {
            text.parse().map_err(|()| {
                format!("the color \"{name}\" is \"{text}\", but it has to look like \"#1a2b3c\"")
            })
        };
        Ok(Colors {
            page: color("page", &hex.page)?,
            paper: color("paper", &hex.paper)?,
            text: color("text", &hex.text)?,
            heading: color("heading", &hex.heading)?,
        })
    }
}

/// A color like "#1a2b3c"
#[derive(Debug, Clone, PartialEq)]
pub struct Color {
    text: String,
    rgb: [u8; 3],
}

impl FromStr for Color {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let digits = text.strip_prefix('#').ok_or(())?;
        // from_str_radix alone would also take "+" or fewer digits.
        let is_hex = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit());
        let value = u32::from_str_radix(digits, 16).map_err(|_| ())?;
        let [_, red, green, blue] = value.to_be_bytes();
        is_hex
            .then(|| Color {
                text: text.into(),
                rgb: [red, green, blue],
            })
            .ok_or(())
    }
}

impl std::fmt::Display for Color {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

impl Color {
    /// Red, green and blue
    pub fn rgb(&self) -> [u8; 3] {
        self.rgb
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Font {
    Serif,
    Sans,
}

/// The artwork of a theme, one for each slot. theme.json calls it "images".
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slots {
    pub top: Option<Artwork>,
    pub bottom: Option<Artwork>,
    pub side: Option<Artwork>,
}

impl Slots {
    pub fn get(&self, slot: Slot) -> Option<&Artwork> {
        match slot {
            Slot::Top => self.top.as_ref(),
            Slot::Bottom => self.bottom.as_ref(),
            Slot::Side => self.side.as_ref(),
        }
    }
}

/// The picture of a slot
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Artwork {
    pub file: String,
    #[serde(default)]
    pub alt: String,
    pub ratio: Option<Ratio>,
    #[serde(default)]
    pub focus: Focus,
}

/// Width divided by height. The picture is cropped to it.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(try_from = "f64")]
pub struct Ratio(f64);

impl TryFrom<f64> for Ratio {
    type Error = String;

    fn try_from(ratio: f64) -> Result<Self, String> {
        if ratio <= 0.0 {
            return Err(format!(
                "the ratio {ratio} has to be above 0, such as 2.5 for a picture that is 2.5 times as wide as high"
            ));
        }
        Ok(Ratio(ratio))
    }
}

impl Ratio {
    pub fn get(self) -> f64 {
        self.0
    }
}

/// The point that stays in the crop, from [0, 0] at the top left to [1, 1] at the bottom right
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(try_from = "[f64; 2]")]
pub struct Focus([f64; 2]);

impl TryFrom<[f64; 2]> for Focus {
    type Error = String;

    fn try_from(focus: [f64; 2]) -> Result<Self, String> {
        if !focus.iter().all(|at| (0.0..=1.0).contains(at)) {
            return Err(format!(
                "the focus {focus:?} has to be two numbers from 0 to 1, such as [0.5, 0.8]"
            ));
        }
        Ok(Focus(focus))
    }
}

impl Default for Focus {
    fn default() -> Self {
        Focus([0.5, 0.5])
    }
}

impl Focus {
    /// From the left and from the top
    pub fn get(self) -> [f64; 2] {
        self.0
    }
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

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    /// The value, or the error that reading it from JSON gives
    fn parse<T: DeserializeOwned>(json: Value) -> Result<T, String> {
        serde_json::from_value(json).map_err(|error| error.to_string())
    }

    #[test]
    fn has_defaults() {
        let letter: Letter =
            parse(json!({"subject": "", "language": "de", "outputs": [], "layout": "top"}))
                .unwrap();
        assert_eq!(letter.max_pages.get(), 1);
        assert!(!letter.attach_pdf && !letter.allow_text_changes);
        let artwork: Artwork = parse(json!({"file": "a.png"})).unwrap();
        assert_eq!((artwork.focus.get(), artwork.ratio), ([0.5, 0.5], None));
    }

    #[test]
    fn knows_the_pictures_of_a_layout() {
        assert_eq!(Layout::Top.slots(), [Slot::Top]);
        assert_eq!(Layout::TopBottom.slots(), [Slot::Top, Slot::Bottom]);
        assert_eq!(Layout::Side.slots(), [Slot::Side]);
        let slots: Slots =
            parse(json!({"top": {"file": "t"}, "bottom": {"file": "b"}, "side": {"file": "s"}}))
                .unwrap();
        for (slot, name) in [
            (Slot::Top, "top"),
            (Slot::Bottom, "bottom"),
            (Slot::Side, "side"),
        ] {
            assert_eq!(slots.get(slot).unwrap().file, &name[..1]);
            assert_eq!(slot.name(), name);
        }
        assert!(Slots::default().get(Slot::Top).is_none());
    }

    #[test]
    fn accepts_only_colors_with_six_digits() {
        let color: Color = "#09afAF".parse().unwrap();
        assert_eq!(
            (color.rgb(), color.to_string()),
            ([9, 175, 175], "#09afAF".into())
        );
        let colors = |heading: &str| {
            parse::<Colors>(
                json!({"page": "#000000", "paper": "#ffffff", "text": "#000000", "heading": heading}),
            )
        };
        assert_eq!(colors("#1A2b3c").unwrap().heading.rgb(), [26, 43, 60]);
        for color in [
            "",
            "#fff",
            "#1a2b3c4d",
            "1a2b3c4",
            "#1a2b3g",
            "#\u{fc}\u{fc}\u{fc}",
            "#+1+2+3",
        ] {
            let error = colors(color).unwrap_err();
            let message = format!(
                "the color \"heading\" is \"{color}\", but it has to look like \"#1a2b3c\""
            );
            assert_eq!(error, message);
        }
    }

    #[test]
    fn needs_at_least_one_page() {
        let letter = |pages: usize| {
            parse::<Letter>(
                json!({"subject": "", "language": "de", "outputs": [], "layout": "top", "max_pages": pages}),
            )
        };
        assert_eq!(letter(2).unwrap().max_pages.get(), 2);
        assert!(
            letter(0)
                .unwrap_err()
                .starts_with("max_pages is 0, but it has to be 1 or more")
        );
    }

    #[test]
    fn accepts_only_language_codes() {
        for code in ["de", "en-GB", "gsw", "zh-Hant-TW", "es-419"] {
            let language: Language = parse(json!(code)).unwrap();
            assert_eq!(language.as_str(), code);
            assert_eq!(serde_json::to_value(&language).unwrap(), json!(code));
        }
        let language: Language = parse(json!("en-GB")).unwrap();
        assert_eq!(language.without_region(), "en");
        for code in [
            "",
            "d",
            "deut",
            "German",
            "d3",
            "de-",
            "de-123456789",
            "de_AT",
            "de-\u{e4}",
        ] {
            let error = parse::<Language>(json!(code)).unwrap_err();
            assert!(
                error.starts_with(&format!("the language \"{code}\" has to be")),
                "{error}"
            );
        }
    }

    #[test]
    fn accepts_only_ratios_and_focus_points_that_fit() {
        let artwork: Artwork = parse(json!({"file": "a", "ratio": 0.1, "focus": [0, 1]})).unwrap();
        assert_eq!(
            (artwork.ratio.unwrap().get(), artwork.focus.get()),
            (0.1, [0.0, 1.0])
        );
        for ratio in [0.0, -1.0] {
            let error = parse::<Ratio>(json!(ratio)).unwrap_err();
            assert!(
                error.starts_with(&format!("the ratio {ratio} has to be above 0")),
                "{error}"
            );
        }
        for focus in [[-0.1, 0.5], [0.5, 1.1]] {
            let error = parse::<Focus>(json!(focus)).unwrap_err();
            assert!(error.starts_with("the focus "), "{error}");
            assert!(
                error.contains("has to be two numbers from 0 to 1"),
                "{error}"
            );
        }
    }
}
