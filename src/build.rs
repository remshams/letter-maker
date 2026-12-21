//! Makes the outputs that letter.json asks for.
use std::{fs, path::Path};

use anyhow::{Context, Result, bail};

use crate::{
    check, config,
    config::{Letter, Output, Theme},
    email::{self, Picture},
    images, import, pdf, text,
};

/// Widths in pixels, twice the size in the email so that pictures stay sharp
const EMAIL: u32 = 1280;
const EMAIL_SIDE: u32 = 380;
/// About 300 dots per inch on A4
const PRINT: u32 = 2480;
const PRINT_SIDE: u32 = 1100;
const BIG_MAIL: usize = 5_000_000;

pub fn run(job: &Path) -> Result<()> {
    let letter: Letter = config::read(&job.join("letter.json"))?;
    let folder = job.join("theme");
    if !folder.join("theme.json").is_file() {
        bail!(
            "{} is missing. Copy one of the themes from the skill to {} or write a new one.",
            folder.join("theme.json").display(),
            folder.display()
        );
    }
    let theme: Theme = config::read(&folder.join("theme.json"))?;
    theme.check()?;
    if letter.outputs.is_empty() {
        bail!("\"outputs\" in letter.json is empty. Choose from email, html, pdf and markdown.");
    }
    let markdown = fs::read_to_string(job.join("content.md")).context("cannot read content.md")?;
    let blocks = text::parse(&markdown);
    let mut warnings = check::unreadable(&theme);

    let changes = check::changes(&original(job)?, &text::plain(&blocks, false));
    if !changes.is_empty() && !letter.allow_text_changes {
        bail!(
            "the words in content.md are not the words of the original:\n  {}\nPut the original words back. Only if the user asked for the change, set \"allow_text_changes\": true in letter.json.",
            changes.join("\n  ")
        );
    }

    // Pictures: first the ones around the text, then the ones in it. Email and PDF use the same names in different sizes.
    let mut mail = Vec::new();
    let mut print = Vec::new();
    for name in letter.layout.slots() {
        let Some(slot) = theme.images.get(name) else {
            bail!(
                "the layout needs a picture \"{name}\", but theme.json has none under \"images\""
            );
        };
        let (screen, paper) = if *name == "side" {
            (EMAIL_SIDE, PRINT_SIDE)
        } else {
            (EMAIL, PRINT)
        };
        let image = images::flatten(
            &images::crop(images::open(&folder.join(&slot.file), paper)?, slot),
            &theme.colors.paper,
        );
        if image.width() < screen / 2 {
            warnings.push(format!(
                "the picture {} is only {} pixels wide and will look blurred",
                slot.file,
                image.width()
            ));
        }
        for (list, width) in [(&mut mail, screen), (&mut print, paper)] {
            let image = images::encode(&image, width)?;
            list.push(Picture {
                name: format!("{name}.{}", image.extension),
                image,
            });
        }
    }
    let first = mail.len();
    let files: Vec<String> = text::pictures(&blocks);
    for (i, file) in files.iter().enumerate() {
        let image = images::open(&job.join(file), EMAIL)?;
        for (list, width) in [(&mut mail, EMAIL), (&mut print, PRINT)] {
            let image = images::encode(&image, width)?;
            list.push(Picture {
                name: format!("picture-{}.{}", i + 1, image.extension),
                image,
            });
        }
    }
    warnings.extend(text::notes_inside(&text::plain(&blocks, false)));
    for picture in unused(job, &files) {
        warnings.push(format!("the picture {picture} is not in the letter. Ask the user where it belongs, unless it only shows the style."));
    }
    let find = |file: &str| {
        files
            .iter()
            .position(|known| known == file)
            .map(|i| first + i)
    };

    let output = job.join("output");
    if output.exists() {
        fs::remove_dir_all(&output)?;
    }
    fs::create_dir_all(&output)?;
    let mut made = Vec::new();
    let mut save = |name: &str, bytes: &[u8]| -> Result<()> {
        fs::write(output.join(name), bytes)?;
        made.push(format!(
            "{} ({} KB)",
            output.join(name).display(),
            bytes.len().div_ceil(1000)
        ));
        Ok(())
    };
    let wants = |output| letter.outputs.contains(&output);
    let attach = letter.attach_pdf && wants(Output::Email);

    let mut document = None;
    if wants(Output::Pdf) || attach {
        let missing = check::missing_letters(&text::plain(&blocks, false));
        if !missing.is_empty() {
            warnings.push(format!(
                "the PDF fonts do not have these characters: {}",
                missing.iter().collect::<String>()
            ));
        }
        let made = pdf::make(&letter, &theme, &blocks, &print, &find)?;
        if made.pages > letter.max_pages {
            warnings.push(format!("the PDF has {} pages, but max_pages is {}. Use a smaller picture or allow more pages.", made.pages, letter.max_pages));
        }
        println!("PDF: {} page(s), text {} pt", made.pages, made.size);
        document = Some(made.bytes);
    }
    if let Some(bytes) = document.as_ref().filter(|_| wants(Output::Pdf)) {
        save("letter.pdf", bytes)?;
    }
    if wants(Output::Email) || wants(Output::Html) {
        let html = email::html(&letter, &theme, &blocks, &mail, &find);
        save("letter.html", email::standalone(&html, &mail).as_bytes())?;
        if wants(Output::Email) {
            if letter.subject.trim().is_empty() {
                warnings.push("the email has no subject. Set it in letter.json.".into());
            }
            let draft = email::draft(
                &letter.subject,
                &html,
                &text::plain(&blocks, true),
                &mail,
                document
                    .as_deref()
                    .filter(|_| attach)
                    .map(|bytes| ("letter.pdf", bytes)),
            );
            if draft.len() > BIG_MAIL {
                warnings.push(format!(
                    "the email has {} MB. Some mail servers reject big mails.",
                    draft.len() / 1_000_000
                ));
            }
            save("letter.eml", draft.as_bytes())?;
            // The same mail as a template, which Outlook for Mac opens as a new mail
            save("letter.emltpl", draft.as_bytes())?;
        }
    }
    if wants(Output::Markdown) {
        save("letter.md", markdown.as_bytes())?;
        for file in &files {
            let target = output.join(file);
            if target.starts_with(&output) && !file.contains("..") {
                fs::create_dir_all(target.parent().unwrap_or(&output))?;
                fs::copy(job.join(file), target)?;
            }
        }
    }

    println!(
        "{}",
        if changes.is_empty() {
            "Words: the same as in the original"
        } else {
            "Words: changed, as allowed in letter.json"
        }
    );
    changes.iter().for_each(|change| println!("  {change}"));
    made.iter().for_each(|file| println!("Made {file}"));
    warnings
        .iter()
        .for_each(|warning| println!("WARNING: {warning}"));
    Ok(())
}

/// The words of the original file. It is read again each time, so that editing content.md cannot hide a change.
fn original(job: &Path) -> Result<String> {
    let folder = job.join("input");
    let file = fs::read_dir(&folder)
        .with_context(|| format!("cannot read {}", folder.display()))?
        .flatten()
        .map(|entry| entry.path())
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
