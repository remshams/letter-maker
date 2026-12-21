//! Starts a letter: copies the originals and writes content.md and letter.json.
use std::{
    collections::HashSet,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};

use crate::{
    config::{Layout, Letter, Output},
    docx, text,
};

#[derive(Default)]
pub struct Source {
    pub markdown: String,
    pub plain: String,
    pub subject: String,
    pub images: Vec<(String, Vec<u8>)>,
    pub warnings: Vec<String>,
}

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
        language: language(&source.plain).into(),
        outputs: vec![Output::Email, Output::Pdf],
        layout: Layout::TopBottom,
        attach_pdf: false,
        max_pages: 1,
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

fn language(text: &str) -> &'static str {
    let text = text.to_lowercase();
    let words = [" und ", " die ", " der ", " wir ", " für "];
    let found = words.iter().filter(|word| text.contains(*word)).count();
    if found >= 2 { "de" } else { "en" }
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

/// `names` are the pictures that the user supplied.
pub fn read(file: &Path, names: &[String]) -> Result<Source> {
    let mut source = from_file(file, names)?;
    // The notes on lines of their own are already pictures.
    source.warnings.extend(text::notes_inside(&source.plain));
    if source.plain.trim().is_empty() {
        bail!("there is no text in {}", file.display());
    }
    Ok(source)
}

fn from_file(file: &Path, names: &[String]) -> Result<Source> {
    let kind = file.extension().unwrap_or_default();
    let kind = kind.to_string_lossy().to_lowercase();
    match kind.as_str() {
        "docx" => from_word(file, names),
        "txt" | "text" => decode(file).map(|text| from_text(&text, names)),
        "md" | "markdown" => decode(file).map(|text| from_markdown(&text, names)),
        "doc" => bail!(
            "old .doc files cannot be read. Save it as .docx first. On a Mac: textutil -convert docx \"{}\"",
            file.display()
        ),
        _ => bail!("cannot read .{kind} files. Use .docx, .txt or .md."),
    }
}

fn decode(file: &Path) -> Result<String> {
    let bytes = fs::read(file).with_context(|| format!("cannot read {}", file.display()))?;
    // Old Windows programs save text without UTF-8.
    let text = String::from_utf8(bytes).unwrap_or_else(|error| {
        let (text, ..) = encoding_rs::WINDOWS_1252.decode(error.as_bytes());
        text.into_owned()
    });
    let text = text.trim_start_matches('\u{feff}');
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

fn from_word(file: &Path, names: &[String]) -> Result<Source> {
    if !file.is_file() {
        bail!("cannot find {}", file.display());
    }
    let document = docx::read(file, names)?;
    let source = Source {
        markdown: document.markdown,
        plain: document.plain,
        images: document.images,
        warnings: document.warnings,
        ..Source::default()
    };
    Ok(without_subject(source))
}

fn from_markdown(markdown: &str, names: &[String]) -> Source {
    let mut warnings = Vec::new();
    let letter = after_settings(markdown).unwrap_or(markdown);
    if letter != markdown {
        warnings.push("the lines between --- at the start of the file are settings of another program, so they were not imported. If they belong to the letter, remove both --- and import the file again into a new folder.".into());
    }
    let placed = text::place_pictures(letter, names, &mut warnings);
    let mut source = without_subject(Source {
        plain: text::plain(&text::parse(&placed), false),
        markdown: placed,
        warnings,
        ..Source::default()
    });
    // Markdown can read the next line differently when the subject is gone.
    source.plain = text::plain(&text::parse(&source.markdown), false);
    source
        .warnings
        .extend(text::unused_links(&source.markdown, letter));
    source
}

/// The text behind settings like "title: Party" that note programs write between two lines of dashes
fn after_settings(markdown: &str) -> Option<&str> {
    let (settings, letter) = markdown.strip_prefix("---\n")?.split_once("\n---\n")?;
    let (name, _) = settings.split_once(':')?;
    (!name.contains(char::is_whitespace)).then_some(letter)
}

/// An empty line starts a paragraph, a single line break stays a line break. A paragraph like "# Title" is a heading.
fn from_text(text: &str, names: &[String]) -> Source {
    let (mut markdown, mut plain, mut warnings) = (Vec::new(), Vec::new(), Vec::new());
    for lines in paragraphs(text) {
        if let Some(picture) = text::note_picture(lines[0], names, &mut warnings) {
            markdown.push(picture);
        } else if let Some((level, title)) = heading(&lines) {
            markdown.push(text::heading(level, &text::escape(title)));
            plain.push(title.to_string());
        } else {
            let lines = lines.join("\n");
            markdown.push(text::escape_lines(&lines));
            plain.push(lines);
        }
    }
    without_subject(Source {
        markdown: markdown.join("\n\n") + "\n",
        plain: plain.join("\n\n"),
        warnings,
        ..Source::default()
    })
}

/// The lines of each paragraph. A picture note is always a paragraph.
fn paragraphs(text: &str) -> Vec<Vec<&str>> {
    let mut paragraphs = vec![Vec::new()];
    for line in text.split('\n').map(str::trim) {
        if text::is_note(line) {
            paragraphs.extend([vec![line], Vec::new()]);
        } else if line.is_empty() {
            paragraphs.push(Vec::new());
        } else {
            paragraphs.last_mut().unwrap().push(line);
        }
    }
    paragraphs.retain(|lines| !lines.is_empty());
    paragraphs
}

/// The level and the title of a line like "# Title"
fn heading<'a>(lines: &[&'a str]) -> Option<(usize, &'a str)> {
    let [line] = lines else { return None };
    let (marks, title) = line.split_once(' ')?;
    matches!(marks, "#" | "##" | "###").then_some((marks.len(), title.trim()))
}

/// A first line like "Betreff: Frohe Weihnachten" is the subject and not part of the letter.
fn without_subject(source: Source) -> Source {
    let mut lines: Vec<&str> = source.markdown.split('\n').collect();
    // A picture can stand above the subject.
    let is_text = |line: &&str| !line.trim().is_empty() && !line.starts_with("![");
    let Some(i) = lines.iter().position(is_text) else {
        return source;
    };
    // The text can follow after a line break.
    let line = lines[i].strip_suffix('\\').unwrap_or(lines[i]);
    let line = text::plain(&text::parse(line), false);
    let rest = source.plain.trim_start().strip_prefix(line.as_str());
    let (Some(subject), Some(rest)) = (subject(&line), rest) else {
        return source;
    };
    let removed = lines.remove(i);
    // In Markdown the subject can be a heading with a line of "=" or "-" below it.
    if !removed.trim_start().starts_with('#') && lines.get(i).is_some_and(|line| is_underline(line))
    {
        lines.remove(i);
    }
    Source {
        markdown: lines.join("\n").trim_start().to_string(),
        subject: subject.to_string(),
        plain: rest.trim_start().to_string(),
        ..source
    }
}

fn is_underline(line: &str) -> bool {
    let line = line.trim();
    !line.is_empty() && (line.trim_matches('=').is_empty() || line.trim_matches('-').is_empty())
}

fn subject(line: &str) -> Option<&str> {
    let (label, subject) = line.split_once(':')?;
    let label = label.trim().to_lowercase();
    matches!(label.as_str(), "betreff" | "subject").then_some(subject.trim())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn source(name: &str, content: &str) -> Result<Source> {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join(name);
        fs::write(&file, content).unwrap();
        read(&file, &["cookies.jpg".into()])
    }

    #[test]
    fn reads_windows_text_with_a_subject() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("brief.txt");
        fs::write(
            &file,
            b"Betreff: Gr\xfc\xdfe\r\n\r\nLiebe Alle,\r\n\r\n1. Advent\r\nIhr Team\r\n",
        )
        .unwrap();
        let source = read(&file, &[]).unwrap();
        assert_eq!(source.subject, "Grüße");
        assert_eq!(source.markdown, "Liebe Alle,\n\n1\\. Advent\\\nIhr Team\n");
        assert_eq!(
            text::words(&text::plain(&text::parse(&source.markdown), false)),
            text::words(&source.plain)
        );
    }

    #[test]
    fn reads_a_heading_in_a_text_file() {
        let source = source("a.txt", "Betreff: Fest\n\n# Unser Fest\n\n#danke an alle\n").unwrap();
        assert_eq!(source.markdown, "# Unser Fest\n\n\\#danke an alle\n");
        assert_eq!(source.plain, "Unser Fest\n\n#danke an alle");
    }

    #[test]
    fn reads_notes_in_a_text_file() {
        let source = source(
            "a.txt",
            "[Picture: top.png, full]\nSubject: Hi\n\nDear all,\n[Picture: Cookies]\nbye\nAnna",
        )
        .unwrap();
        assert_eq!(source.subject, "Hi");
        assert_eq!(
            source.markdown.replace("\n\n\n", "\n\n"),
            "![](images/top.png \"full centered\")\n\nDear all,\n\n![](images/cookies.jpg \"medium centered\")\n\nbye\\\nAnna\n"
        );
        assert_eq!(source.plain, "Dear all,\n\nbye\nAnna");
    }

    #[test]
    fn reads_a_markdown_file() {
        let source = source(
            "a.MD",
            "\u{feff}Subject: Hi\n\n**Dear** all\r[Bild: cookies]\n![](cookies.jpg)",
        )
        .unwrap();
        assert_eq!(source.subject, "Hi");
        assert_eq!(
            source.markdown,
            "**Dear** all\n\n![](images/cookies.jpg \"medium centered\")\n\n![](images/cookies.jpg)"
        );
        assert_eq!(source.plain, "Dear all");
    }

    #[test]
    fn warns_about_notes() {
        for name in ["a.txt", "a.md"] {
            let source = source(name, "a [Bild: cookies] b\n[Bild: cookies, smal]").unwrap();
            assert_eq!(source.warnings.len(), 2);
        }
    }

    #[test]
    fn leaves_out_settings_with_a_warning() {
        let source = source("a.md", "---\ntitle: x\n---\nSubject: Hi\n\nDear all").unwrap();
        assert_eq!(source.subject, "Hi");
        assert_eq!(source.markdown, "Dear all");
        assert_eq!(source.plain, "Dear all");
        assert!(source.warnings[0].contains("not imported"));
    }

    #[test]
    fn keeps_text_between_dashes_at_the_start() {
        for text in ["Dear all,\nthanks", "Dear all: thanks"] {
            let source = source("a.md", &format!("---\n{text}\n---\n\nBye")).unwrap();
            assert_eq!(source.plain, text.replace('\n', " ") + "\n\nBye");
            assert!(source.warnings.is_empty());
        }
    }

    #[test]
    fn takes_only_one_line_as_the_subject() {
        for (name, text) in [
            ("a.md", "Subject: Hi\nDear all"),
            ("a.md", "**Subject:** Hi  \nDear all"),
            ("a.txt", "Subject: Hi\nDear all"),
        ] {
            let source = source(name, text).unwrap();
            assert_eq!(source.subject, "Hi");
            assert_eq!(source.markdown.trim(), "Dear all");
            assert_eq!(source.plain, "Dear all");
        }
    }

    #[test]
    fn takes_a_subject_that_is_a_heading() {
        for text in [
            "# Subject: Hi\nDear",
            "Subject: Hi\n  ===\nDear",
            "Subject: Hi\n---\n\nDear",
        ] {
            let source = source("a.md", text).unwrap();
            assert_eq!(source.subject, "Hi");
            assert_eq!(source.markdown.trim(), "Dear");
        }
        for (name, text) in [
            ("a.txt", "Subject: Hi\n\n===\nDear"),
            ("a.md", " # Subject: Hi\n===\nDear"),
        ] {
            let plain = source(name, text).unwrap().plain;
            assert_eq!(text::words(&plain), ["===", "Dear"]);
        }
    }

    #[test]
    fn warns_about_text_that_markdown_reads_as_an_unused_link() {
        let source = source("a.md", "Subject: Hi\n[Anna]: hello\n\nBye").unwrap();
        assert_eq!(source.plain, "Bye");
        assert_eq!(source.warnings.len(), 1);
        let source = self::source("a.md", "Hi ![x][pic]\n\n[pic]: cookies.jpg").unwrap();
        assert!(source.warnings.is_empty());
        let settings = "---\ntags: [ps]\n---\nHi\n\n[PS]: Danke!";
        assert_eq!(self::source("a.md", settings).unwrap().warnings.len(), 2);
    }

    #[test]
    fn leaves_a_subject_beside_a_picture_in_the_text() {
        let source = source("a.md", "![](cookies.jpg)Subject: Hi\n\nDear all").unwrap();
        assert_eq!(source.subject, "");
        assert_eq!(source.plain, "Subject: Hi\n\nDear all");
        assert!(source.markdown.ends_with("Subject: Hi\n\nDear all"));
    }

    #[test]
    fn keeps_a_first_line_with_a_colon() {
        let source = source("a.txt", "Subjects: a\nb").unwrap();
        assert_eq!(source.subject, "");
        assert_eq!(source.plain, "Subjects: a\nb");
    }

    #[test]
    fn says_why_a_file_cannot_be_read() {
        let error = |name: &str| source(name, " ").err().unwrap().to_string();
        assert!(error("a.doc").contains("Save it as .docx first"));
        assert!(error("a.pdf").contains("cannot read .pdf files"));
        assert!(error("a.txt").contains("there is no text in"));
        let missing = |name: &str| read(Path::new(name), &[]).err().unwrap().to_string();
        assert_eq!(missing("no/a.docx"), "cannot find no/a.docx");
        assert_eq!(missing("no/a.txt"), "cannot read no/a.txt");
    }

    #[test]
    fn guesses_the_language() {
        assert_eq!(language("Danke und Gruß an die Gäste"), "de");
        assert_eq!(language("Wine und Brot"), "en");
    }

    proptest! {
        #[test]
        fn reading_text_changes_no_word(name in "a\\.(txt|md)", text in "(Subject: )?([ -~äöü\n]|\\[Bild: a\\]\n|&[a-z]{2,4};|# |- |\n\n){0,25}") {
            if let Ok(source) = source(&name, &text) {
                let back = text::plain(&text::parse(&source.markdown), false);
                prop_assert_eq!(text::words(&back), text::words(&source.plain));
            }
        }
    }
}
