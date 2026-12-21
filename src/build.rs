//! Makes the outputs that letter.json asks for.
use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use image::DynamicImage;

use crate::{
    check, config,
    config::{Letter, Output, Theme},
    email::{self, Picture},
    images, import, pdf,
    text::{self, Block},
};

/// Widths in pixels, twice the size in the email so that pictures stay sharp
const EMAIL: u32 = 1280;
const EMAIL_SIDE: u32 = 380;
/// About 300 dots per inch on A4
const PRINT: u32 = 2480;
const PRINT_SIDE: u32 = 1100;

/// A job folder with everything that the user or the agent wrote
struct Job {
    folder: PathBuf,
    letter: Letter,
    theme: Theme,
    markdown: String,
    blocks: Vec<Block>,
}

/// The pictures around the text, then the ones in it. Email and PDF use the same names in different sizes.
struct Pictures {
    mail: Vec<Picture>,
    print: Vec<Picture>,
    /// How many of them stand around the text
    around: usize,
    /// The files of the ones in the text
    files: Vec<String>,
}

/// The new files. They replace the old ones only when all of them are ready.
#[derive(Default)]
struct Outputs {
    files: Vec<(&'static str, Vec<u8>)>,
    /// Pictures that `letter.md` names, with their path in the job
    pictures: Vec<(String, Vec<u8>)>,
}

pub fn run(folder: &Path) -> Result<()> {
    let job = Job::read(folder)?;
    let mut warnings = check::unreadable(&job.theme);
    warnings.extend(text::notes_inside(&job.plain()));
    let changes = job.changes()?;
    let made = write(&job, &mut warnings)?;
    report(&changes, &made, &warnings);
    Ok(())
}

fn write(job: &Job, warnings: &mut Vec<String>) -> Result<Vec<String>> {
    let pictures = Pictures::read(job, warnings)?;
    let mut outputs = Outputs::default();
    let pdf = pdf(job, &pictures, &mut outputs, warnings)?;
    email(job, &pictures, pdf.as_deref(), &mut outputs, warnings);
    markdown(job, &pictures.files, &mut outputs)?;
    let folder = job.folder.join("output");
    outputs.write(&folder).with_context(|| {
        format!(
            "cannot write to {}. Close the files in it and build again",
            folder.display()
        )
    })
}

fn report(changes: &[String], made: &[String], warnings: &[String]) {
    println!(
        "Words: {}",
        if changes.is_empty() {
            "the same as in the original"
        } else {
            "changed, as allowed in letter.json"
        }
    );
    changes.iter().for_each(|change| println!("  {change}"));
    made.iter().for_each(|file| println!("Made {file}"));
    warnings
        .iter()
        .for_each(|warning| println!("WARNING: {warning}"));
}

impl Job {
    fn read(folder: &Path) -> Result<Job> {
        let letter: Letter = config::read(&folder.join("letter.json"))?;
        let theme = theme(&folder.join("theme"))?;
        if letter.outputs.is_empty() {
            bail!(
                "\"outputs\" in letter.json is empty. Choose from email, html, pdf and markdown."
            );
        }
        let markdown = config::read_text(&folder.join("content.md"))?;
        Ok(Job {
            folder: folder.into(),
            letter,
            theme,
            blocks: text::parse(&markdown),
            markdown,
        })
    }

    fn wants(&self, output: Output) -> bool {
        self.letter.outputs.contains(&output)
    }

    /// The text that is compared with the original
    fn plain(&self) -> String {
        text::plain(&self.blocks, false)
    }

    fn attaches_pdf(&self) -> bool {
        self.letter.attach_pdf && self.wants(Output::Email)
    }

    /// Stops when words changed, unless letter.json allows it.
    fn changes(&self) -> Result<Vec<String>> {
        let changes = check::changes(&original(&self.folder)?, &self.plain());
        if !changes.is_empty() && !self.letter.allow_text_changes {
            bail!(
                "the words in content.md are not the words of the original:\n  {}\nPut the original words back. Only if the user asked for the change, set \"allow_text_changes\": true in letter.json.",
                changes.join("\n  ")
            );
        }
        Ok(changes)
    }
}

fn theme(folder: &Path) -> Result<Theme> {
    let file = folder.join("theme.json");
    if !file.is_file() {
        bail!(
            "{} is missing. Copy one of the themes from the skill to {} or write a new one.",
            file.display(),
            folder.display()
        );
    }
    let theme: Theme = config::read(&file)?;
    theme.check()?;
    Ok(theme)
}

impl Pictures {
    fn read(job: &Job, warnings: &mut Vec<String>) -> Result<Pictures> {
        let mut pictures = Pictures {
            mail: Vec::new(),
            print: Vec::new(),
            around: job.letter.layout.slots().len(),
            files: text::pictures(&job.blocks),
        };
        for name in job.letter.layout.slots() {
            pictures.add_around(job, name, warnings)?;
        }
        for (i, file) in pictures.files.clone().iter().enumerate() {
            let image = images::open(&job.folder.join(file), EMAIL)?;
            pictures.add(&format!("picture-{}", i + 1), &image, EMAIL, PRINT)?;
        }
        warnings.extend(unused(&job.folder, &pictures.files).iter().map(|picture| {
            format!("the picture {picture} is not in the letter. Ask the user where it belongs, unless it only shows the style.")
        }));
        Ok(pictures)
    }

    /// Adds the picture that the layout puts at `name`, such as "top".
    fn add_around(&mut self, job: &Job, name: &str, warnings: &mut Vec<String>) -> Result<()> {
        let slot = job.theme.images.get(name).with_context(|| {
            format!(
                "the layout needs a picture \"{name}\", but theme.json has none under \"images\""
            )
        })?;
        let (screen, paper) = if name == "side" {
            (EMAIL_SIDE, PRINT_SIDE)
        } else {
            (EMAIL, PRINT)
        };
        let image = images::open(&job.folder.join("theme").join(&slot.file), paper)?;
        let image = images::flatten(&images::crop(image, slot), &job.theme.colors.paper);
        if image.width() < screen / 2 {
            warnings.push(format!(
                "the picture {} is only {} pixels wide and will look blurred",
                slot.file,
                image.width()
            ));
        }
        self.add(name, &image, screen, paper)
    }

    fn add(&mut self, name: &str, image: &DynamicImage, screen: u32, paper: u32) -> Result<()> {
        for (list, width) in [(&mut self.mail, screen), (&mut self.print, paper)] {
            let image = images::encode(image, width)?;
            list.push(Picture {
                name: format!("{name}.{}", image.extension),
                image,
            });
        }
        Ok(())
    }

    /// The place of a picture from the text in the lists
    fn find(&self, file: &str) -> Option<usize> {
        let i = self.files.iter().position(|known| known == file)?;
        Some(self.around + i)
    }
}

impl Outputs {
    /// Deletes the old files, writes the new ones and returns their names.
    fn write(&self, folder: &Path) -> Result<Vec<String>> {
        empty(folder)?;
        for (name, bytes) in &self.pictures {
            let file = folder.join(name);
            fs::create_dir_all(file.parent().unwrap())?;
            fs::write(file, bytes)?;
        }
        let write = |(name, bytes): &(&str, Vec<u8>)| {
            let file = folder.join(name);
            fs::write(&file, bytes)?;
            let size = bytes.len().div_ceil(1000);
            Ok(format!("{} ({size} KB)", file.display()))
        };
        self.files.iter().map(write).collect()
    }
}

fn empty(folder: &Path) -> Result<()> {
    if folder.exists() {
        fs::remove_dir_all(folder)?;
    }
    fs::create_dir_all(folder)?;
    Ok(())
}

/// Makes the PDF, and returns it when the email needs it as an attachment.
fn pdf(
    job: &Job,
    pictures: &Pictures,
    outputs: &mut Outputs,
    warnings: &mut Vec<String>,
) -> Result<Option<Vec<u8>>> {
    if !job.attaches_pdf() && !job.wants(Output::Pdf) {
        return Ok(None);
    }
    warnings.extend(check::characters(&job.plain()));
    let bytes = pages(job, pictures, warnings)?;
    if job.wants(Output::Pdf) {
        outputs.files.push(("letter.pdf", bytes.clone()));
    }
    Ok(job.attaches_pdf().then_some(bytes))
}

fn pages(job: &Job, pictures: &Pictures, warnings: &mut Vec<String>) -> Result<Vec<u8>> {
    let find = |file: &str| pictures.find(file);
    let made = pdf::make(&job.letter, &job.theme, &job.blocks, &pictures.print, &find)?;
    let most = job.letter.max_pages;
    if made.pages > most {
        warnings.push(format!("the PDF has {} pages, but max_pages is {most}. Use a smaller picture or allow more pages.", made.pages));
    }
    println!("PDF: {} page(s), text {} pt", made.pages, made.size);
    Ok(made.bytes)
}

fn email(
    job: &Job,
    pictures: &Pictures,
    pdf: Option<&[u8]>,
    outputs: &mut Outputs,
    warnings: &mut Vec<String>,
) {
    if !job.wants(Output::Email) && !job.wants(Output::Html) {
        return;
    }
    let find = |file: &str| pictures.find(file);
    let html = email::html(&job.letter, &job.theme, &job.blocks, &pictures.mail, &find);
    let page = email::standalone(&html, &pictures.mail);
    outputs.files.push(("letter.html", page.into()));
    if !job.wants(Output::Email) {
        return;
    }
    let subject = &job.letter.subject;
    let plain = text::plain(&job.blocks, true);
    let pdf = pdf.map(|bytes| ("letter.pdf", bytes));
    let draft = email::draft(subject, &html, &plain, &pictures.mail, pdf);
    warnings.extend(check::email(subject, draft.len()));
    outputs.files.push(("letter.eml", draft.clone().into()));
    // The same mail as a template, which Outlook for Mac opens as a new mail
    outputs.files.push(("letter.emltpl", draft.into()));
}

fn markdown(job: &Job, pictures: &[String], outputs: &mut Outputs) -> Result<()> {
    if !job.wants(Output::Markdown) {
        return Ok(());
    }
    outputs
        .files
        .push(("letter.md", job.markdown.clone().into()));
    // A picture outside of the job keeps its path.
    let inside = |file: &&String| Path::new(file).is_relative() && !file.contains("..");
    for file in pictures.iter().filter(inside) {
        let bytes = fs::read(job.folder.join(file))?;
        outputs.pictures.push((file.clone(), bytes));
    }
    Ok(())
}

/// The words of the original file. It is read again each time, so that editing content.md cannot hide a change.
fn original(job: &Path) -> Result<String> {
    let folder = job.join("input");
    let file = fs::read_dir(&folder)
        .with_context(|| format!("cannot read {}", folder.display()))?
        .flatten()
        .map(|entry| entry.path())
        // Word puts "~$a.docx" next to an open file, and macOS can add "._a.docx".
        .filter(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            !name.starts_with("~$") && !name.starts_with("._")
        })
        .find(|path| {
            let kind = path
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            ["docx", "txt", "text", "md", "markdown"].contains(&kind.as_str())
        });
    Ok(import::read(
        &file.with_context(|| format!("{} does not hold the original text", folder.display()))?,
        &[],
    )?
    .plain)
}

/// Pictures that are neither in the text nor, under any name, in the theme
fn unused(job: &Path, used: &[String]) -> Vec<String> {
    let list = |folder: &str| {
        fs::read_dir(job.join(folder))
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_file())
            .collect::<Vec<_>>()
    };
    let used: Vec<_> = used
        .iter()
        .filter_map(|file| job.join(file).canonicalize().ok())
        .collect();
    let theme = list("theme");
    let mut out: Vec<String> = list("images")
        .iter()
        .filter(|path| !path.canonicalize().is_ok_and(|path| used.contains(&path)))
        .filter(|path| {
            !theme.iter().any(|other| {
                other.file_name() == path.file_name() || fs::read(other).ok() == fs::read(path).ok()
            })
        })
        .map(|path| {
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| !name.starts_with('.'))
        .collect();
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pictures of a job with one picture around the text that is `width` pixels wide
    fn pictures(layout: &str, width: u32) -> (Pictures, Vec<String>) {
        let folder = tempfile::tempdir().unwrap();
        let theme = folder.path().join("theme");
        fs::create_dir(&theme).unwrap();
        DynamicImage::new_rgb8(width, 9)
            .save(theme.join("a.png"))
            .unwrap();
        let slot = serde_json::json!({"file": "a.png"});
        let job = Job {
            folder: folder.path().into(),
            letter: serde_json::from_value(serde_json::json!({
                "subject": "", "language": "", "outputs": [], "layout": layout
            }))
            .unwrap(),
            theme: serde_json::from_value(serde_json::json!({
                "colors": {"page": "#ffffff", "paper": "#ffffff", "text": "#000000", "heading": "#000000"},
                "font": "sans",
                "images": {"top": slot, "side": slot}
            }))
            .unwrap(),
            markdown: String::new(),
            blocks: vec![],
        };
        let mut warnings = Vec::new();
        (Pictures::read(&job, &mut warnings).unwrap(), warnings)
    }

    #[test]
    fn makes_pictures_for_screen_and_paper() {
        for (layout, screen, paper) in [("top", 1280, 2480), ("side", 380, 1100)] {
            let (pictures, _) = pictures(layout, 3000);
            assert_eq!(pictures.mail[0].name, format!("{layout}.png"));
            assert_eq!(pictures.mail[0].image.width, screen);
            assert_eq!(pictures.print[0].image.width, paper);
        }
    }

    #[test]
    fn finds_the_pictures_of_the_text_behind_the_others() {
        let (mut pictures, _) = pictures("top", 700);
        pictures.files = vec!["a.jpg".into(), "b.jpg".into()];
        assert_eq!(pictures.find("a.jpg"), Some(1));
        assert_eq!(pictures.find("b.jpg"), Some(2));
        assert_eq!(pictures.find("c.jpg"), None);
    }

    #[test]
    fn warns_about_blurred_pictures() {
        for (layout, width, count) in [("top", 639, 1), ("top", 640, 0), ("side", 190, 0)] {
            assert_eq!(pictures(layout, width).1.len(), count);
        }
    }

    #[test]
    fn finds_pictures_that_are_not_used() {
        let folder = tempfile::tempdir().unwrap();
        let write = |file: &str, content: &str| {
            let file = folder.path().join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        };
        assert!(unused(folder.path(), &[]).is_empty());
        for (file, content) in [
            ("theme/same-name.jpg", "1"),
            ("theme/other-name.jpg", "2"),
            ("images/same-name.jpg", "3"),
            ("images/same-content.jpg", "2"),
            ("images/used.jpg", "4"),
            ("images/b.jpg", "5"),
            ("images/a.jpg", "6"),
            ("images/.hidden", "7"),
            ("images/folder/c.jpg", "8"),
        ] {
            write(file, content);
        }
        let used = ["images/../images/used.jpg".to_string()];
        assert_eq!(unused(folder.path(), &used), ["a.jpg", "b.jpg"]);
    }
}
