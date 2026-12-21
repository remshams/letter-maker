//! Starts a letter: copies the original and the pictures and writes content.md and letter.json.
use std::{
    collections::HashSet,
    ffi::OsStr,
    fs,
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

use anyhow::{Result, bail};

use crate::{
    config::{Language, Layout, Letter, Output},
    original::{Source, read},
    text,
};

pub fn run(file: &Path, pictures: &[PathBuf], job: &Path) -> Result<()> {
    if job.join("letter.json").exists() {
        bail!(
            "{} already holds a letter. Choose a new folder with --job.",
            job.display()
        );
    }
    if let Some(picture) = pictures.iter().find(|picture| !picture.is_file()) {
        bail!("cannot find the picture {}", picture.display());
    }
    let supplied: Vec<String> = pictures
        .iter()
        .map(|picture| name(picture).to_string_lossy().into_owned())
        .collect();
    let source = read(file, &supplied)?;
    check_names(
        supplied
            .iter()
            .chain(source.images.iter().map(|(name, _)| name)),
    )?;
    let letter = Letter {
        subject: source.subject.clone(),
        language: language(&source.plain),
        outputs: vec![Output::Email, Output::Pdf],
        layout: Layout::TopBottom,
        attach_pdf: false,
        max_pages: NonZeroUsize::MIN,
        allow_text_changes: false,
    };
    write(job, file, pictures, &source, &letter)?;
    report(job, &source)
}

/// Stops when one picture would replace another. macOS and Windows ignore upper case.
fn check_names<'a>(names: impl Iterator<Item = &'a String>) -> Result<()> {
    let mut known = HashSet::new();
    for name in names {
        if !known.insert(name.to_lowercase()) {
            bail!(
                "two pictures have the name {name}. If they are the same, for example because the Word file holds it too, leave one out. Otherwise rename one, also in the text."
            );
        }
    }
    Ok(())
}

fn name(path: &Path) -> &OsStr {
    path.file_name().unwrap_or_default()
}

fn language(text: &str) -> Language {
    let text = text.to_lowercase();
    let words = [" und ", " die ", " der ", " wir ", " für "];
    let found = words.iter().filter(|word| text.contains(*word)).count();
    let code = if found >= 2 { "de" } else { "en" };
    Language::try_from(code.to_string()).expect("de and en are language codes")
}

fn write(
    job: &Path,
    file: &Path,
    pictures: &[PathBuf],
    source: &Source,
    letter: &Letter,
) -> Result<()> {
    copy(file, &job.join("input"))?;
    write_pictures(pictures, source, &job.join("images"))?;
    fs::write(job.join("content.md"), &source.markdown)?;
    let json = serde_json::to_string_pretty(letter)? + "\n";
    fs::write(job.join("letter.json"), json)?;
    Ok(())
}

fn copy(file: &Path, folder: &Path) -> Result<()> {
    fs::create_dir_all(folder)?;
    // The file can already be in this folder, and fs::copy would empty it.
    fs::write(folder.join(name(file)), fs::read(file)?)?;
    Ok(())
}

fn write_pictures(pictures: &[PathBuf], source: &Source, folder: &Path) -> Result<()> {
    fs::create_dir_all(folder)?;
    for picture in pictures {
        copy(picture, folder)?;
    }
    for (name, bytes) in &source.images {
        fs::write(folder.join(name), bytes)?;
    }
    Ok(())
}

/// Tells the agent what the job holds and what to do next.
fn report(job: &Path, source: &Source) -> Result<()> {
    let subject = match source.subject.as_str() {
        "" => "none found, set it in letter.json",
        subject => subject,
    };
    println!("Wrote {}", job.join("content.md").display());
    println!("Wrote {}", job.join("letter.json").display());
    println!("Words: {}", text::words(&source.plain).len());
    println!("Subject: {subject}");
    report_pictures(job, &text::pictures(&text::parse(&source.markdown)))?;
    for warning in &source.warnings {
        println!("WARNING: {warning}");
    }
    println!(
        "Next: put a theme into {} and run build.",
        job.join("theme").display()
    );
    Ok(())
}

/// Lists the pictures of the job. `used` are the ones that the text names.
fn report_pictures(job: &Path, used: &[String]) -> Result<()> {
    let images = job.join("images");
    let mut names: Vec<_> = fs::read_dir(&images)?
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let none = if names.is_empty() { " none" } else { "" };
    println!("Pictures in {}:{none}", images.display());
    for name in &names {
        let is_used = used.contains(&format!("images/{name}"));
        let note = if is_used { "" } else { " (not in the text)" };
        println!("  {name}{note}");
    }
    for picture in used.iter().filter(|picture| !job.join(picture).is_file()) {
        println!(
            "WARNING: the text names the picture {picture}, but it was not supplied. Copy it into {} and correct its name in content.md, or remove it there.",
            images.display()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guesses_the_language() {
        assert_eq!(language("Danke und Gruß an die Gäste").as_str(), "de");
        assert_eq!(language("Wine und Brot").as_str(), "en");
    }
}
