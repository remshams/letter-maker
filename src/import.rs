//! Starts a letter: copies the originals and writes content.md and letter.json.
use std::{fs, path::Path};

use anyhow::{Context, Result, bail};

use crate::{
    config::{Layout, Letter, Output},
    docx, text,
};

pub struct Source {
    pub markdown: String,
    pub plain: String,
    pub subject: String,
    pub images: Vec<(String, Vec<u8>)>,
    pub warnings: Vec<String>,
}

pub fn run(file: &Path, pictures: &[std::path::PathBuf], job: &Path) -> Result<()> {
    if job.join("letter.json").exists() {
        bail!("{} already holds a letter. Choose a new folder with --job.", job.display());
    }
    if let Some(picture) = pictures.iter().find(|picture| !picture.is_file()) {
        bail!("cannot find the picture {}", picture.display());
    }
    let source = read(file)?;
    fs::create_dir_all(job.join("input"))?;
    fs::create_dir_all(job.join("images"))?;
    let name = |path: &Path| path.file_name().unwrap_or_default().to_os_string();
    fs::copy(file, job.join("input").join(name(file)))?;
    for picture in pictures {
        fs::copy(picture, job.join("images").join(name(picture)))?;
    }
    for (name, bytes) in &source.images {
        fs::write(job.join("images").join(name), bytes)?;
    }
    fs::write(job.join("content.md"), &source.markdown)?;
    let german = [" und ", " die ", " der ", " wir ", " für "].iter().filter(|word| source.plain.to_lowercase().contains(*word)).count() >= 2;
    let letter = Letter {
        subject: source.subject,
        language: if german { "de" } else { "en" }.into(),
        outputs: vec![Output::Email, Output::Pdf],
        layout: Layout::TopBottom,
        attach_pdf: false,
        max_pages: 1,
        allow_text_changes: false,
    };
    fs::write(job.join("letter.json"), serde_json::to_string_pretty(&letter)? + "\n")?;

    println!("Wrote {}", job.join("content.md").display());
    println!("Wrote {}", job.join("letter.json").display());
    println!("Words: {}", docx::words(&source.plain).len());
    println!("Subject: {}", if letter.subject.is_empty() { "none found, set it in letter.json" } else { &letter.subject });
    println!("Pictures in {}:", job.join("images").display());
    let mut names: Vec<_> = fs::read_dir(job.join("images"))?.flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names.iter().for_each(|name| println!("  {name}"));
    source.warnings.iter().for_each(|warning| println!("WARNING: {warning}"));
    println!("Next: put a theme into {} and run build.", job.join("theme").display());
    Ok(())
}

pub fn read(file: &Path) -> Result<Source> {
    let kind = file.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let decode = || -> Result<String> {
        let bytes = fs::read(file).with_context(|| format!("cannot read {}", file.display()))?;
        // Old Windows programs save text without UTF-8.
        let text = match String::from_utf8(bytes) {
            Ok(text) => text.trim_start_matches('\u{feff}').to_string(),
            Err(error) => encoding_rs::WINDOWS_1252.decode(error.as_bytes()).0.into_owned(),
        };
        Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
    };
    let mut source = match kind.as_str() {
        "docx" => {
            if !file.is_file() {
                bail!("cannot find {}", file.display());
            }
            let document = docx::read(file)?;
            Source { markdown: document.markdown, plain: document.plain, subject: String::new(), images: document.images, warnings: document.warnings }
        }
        "txt" | "text" => {
            let text = decode()?;
            // An empty line starts a paragraph, a single line break stays a line break.
            let paragraphs: Vec<String> = text
                .split('\n')
                .map(str::trim)
                .collect::<Vec<_>>()
                .split(|line| line.is_empty())
                .filter(|lines| !lines.is_empty())
                .map(|lines| text::escape(&lines.join("\n")).replace('\n', "\\\n"))
                .collect();
            Source { markdown: paragraphs.join("\n\n") + "\n", plain: text, subject: String::new(), images: vec![], warnings: vec![] }
        }
        "md" | "markdown" => {
            let markdown = decode()?;
            let blocks = text::parse(&markdown);
            let mut warnings = Vec::new();
            for (picture, _) in text::pictures(&blocks) {
                warnings.push(format!("the text uses the picture {picture}: copy it into the job folder and correct the path in content.md if needed"));
            }
            Source { plain: text::plain(&blocks, false), markdown, subject: String::new(), images: vec![], warnings }
        }
        "doc" => bail!("old .doc files cannot be read. Save it as .docx first. On a Mac: textutil -convert docx \"{}\"", file.display()),
        _ => bail!("cannot read .{kind} files. Use .docx, .txt or .md."),
    };
    take_subject(&mut source);
    if source.plain.trim().is_empty() {
        bail!("there is no text in {}", file.display());
    }
    Ok(source)
}

/// A first line like "Betreff: Frohe Weihnachten" is the subject and not part of the letter.
fn take_subject(source: &mut Source) {
    let line = source.plain.trim_start().lines().next().unwrap_or("").trim().to_string();
    let Some((label, subject)) = line.split_once(':') else { return };
    if !matches!(label.trim().to_lowercase().as_str(), "betreff" | "subject") {
        return;
    }
    source.subject = subject.trim().to_string();
    source.plain = source.plain.trim_start()[line.len()..].trim_start().to_string();
    let rest = source.markdown.trim_start();
    source.markdown = rest.split_once('\n').map_or("", |(_, rest)| rest).trim_start().to_string();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_windows_text_with_a_subject() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("brief.txt");
        fs::write(&file, b"Betreff: Gr\xfc\xdfe\r\n\r\nLiebe Alle,\r\n\r\n1. Advent\r\nIhr Team\r\n").unwrap();
        let source = read(&file).unwrap();
        assert_eq!(source.subject, "Grüße");
        assert_eq!(source.markdown, "Liebe Alle,\n\n1\\. Advent\\\nIhr Team\n");
        assert_eq!(docx::words(&text::plain(&text::parse(&source.markdown), false)), docx::words(&source.plain));
    }
}
