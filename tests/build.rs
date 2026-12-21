//! Runs `letter-maker build` as an agent would.
mod common;

use std::{
    fs,
    path::{Path, PathBuf},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use common::run;

const DRAWING: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="10"><rect width="40" height="10" fill="#336699"/></svg>"##;
const TEXT: &str =
    "Subject: Our party\n\nDear all,\nwe say thanks to Anna.\n\n[Picture: sun.png, small]\n\nBye";

/// A folder with the job `job`, made by `import`
struct Letter(tempfile::TempDir);

impl Letter {
    fn new(text: &str, settings: Value) -> Letter {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("a.txt"), text).unwrap();
        image::RgbImage::from_pixel(30, 20, image::Rgb([200, 100, 0]))
            .save(folder.path().join("sun.png"))
            .unwrap();
        let arguments = ["import", "a.txt", "sun.png", "--job", "job"];
        assert_eq!(run(folder.path(), &arguments).0, 0);
        let letter = Letter(folder);
        let theme = letter.path("theme");
        fs::create_dir(&theme).unwrap();
        fs::write(theme.join("wood.svg"), DRAWING).unwrap();
        let slot = json!({"file": "wood.svg", "alt": "A \"wood\""});
        let theme = json!({
            "colors": {"page": "#eeeeee", "paper": "#ffffff", "text": "#111111", "heading": "#222222"},
            "font": "serif",
            "images": {"top": slot, "bottom": slot, "side": slot}
        });
        letter.write("theme/theme.json", &theme.to_string());
        letter.set("letter.json", settings);
        letter
    }

    fn path(&self, file: &str) -> PathBuf {
        self.0.path().join("job").join(file)
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.path(file)).unwrap()
    }

    fn write(&self, file: &str, content: &str) {
        fs::write(self.path(file), content).unwrap();
    }

    /// Changes these settings in a JSON file.
    fn set(&self, file: &str, settings: Value) {
        let mut json: Value = serde_json::from_str(&self.read(file)).unwrap();
        for (name, value) in settings.as_object().unwrap() {
            json[name] = value.clone();
        }
        self.write(file, &json.to_string());
    }

    fn build(&self) -> String {
        let (code, stdout, stderr) = run(self.0.path(), &["build", "job"]);
        assert_eq!((code, stderr.as_str()), (0, ""));
        stdout
    }

    fn error(&self) -> String {
        let (code, stdout, stderr) = run(self.0.path(), &["build", "job"]);
        assert_eq!((code, stdout.as_str()), (1, ""));
        stderr
    }

    fn outputs(&self) -> Vec<String> {
        names(&self.path("output"))
    }
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// The headers and the content of each part of a mail
fn parts(mail: &str) -> Vec<(String, Vec<u8>)> {
    mail.split("\r\n--letter-maker-")
        .filter_map(|part| part.split_once("base64\r\n\r\n"))
        .map(|(headers, content)| {
            let content: String = content
                .split("\r\n--")
                .next()
                .unwrap()
                .split("\r\n")
                .collect();
            (headers.into(), STANDARD.decode(content).unwrap())
        })
        .collect()
}

#[test]
fn makes_an_email_and_a_pdf() {
    let letter = Letter::new(TEXT, json!({"attach_pdf": true}));
    fs::create_dir(letter.path("output")).unwrap();
    letter.write("output/old.pdf", "old");
    let stdout = letter.build();
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines[..2],
        [
            "PDF: 1 page(s), text 12.5 pt",
            "Words: the same as in the original"
        ]
    );
    assert!(lines[2].starts_with("Made job/output/letter.pdf ("));
    assert_eq!(lines.len(), 6, "{stdout}");
    assert_eq!(
        letter.outputs(),
        ["letter.eml", "letter.emltpl", "letter.html", "letter.pdf"]
    );
    let pdf = fs::read(letter.path("output/letter.pdf")).unwrap();
    assert!(pdf.starts_with(b"%PDF"));
    let size = pdf.len().div_ceil(1000);
    assert!(lines[2].ends_with(&format!("({size} KB)")));

    let mail = letter.read("output/letter.eml");
    assert_eq!(mail, letter.read("output/letter.emltpl"));
    assert!(mail.starts_with("X-Unsent: 1\r\nSubject: Our party\r\n"));
    let parts = parts(&mail);
    let kinds: Vec<&str> = parts
        .iter()
        .map(|(headers, _)| {
            let (_, kind) = headers.split_once("Content-Type: ").unwrap();
            kind.rsplit("Content-Type: ")
                .next()
                .unwrap()
                .split(';')
                .next()
                .unwrap()
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "text/plain",
            "text/html",
            "image/png",
            "image/png",
            "image/png",
            "application/pdf"
        ]
    );
    assert_eq!(
        String::from_utf8_lossy(&parts[0].1),
        "Dear all,\r\nwe say thanks to Anna.\r\n\r\nBye"
    );
    let html = String::from_utf8_lossy(&parts[1].1);
    for picture in ["top.png", "bottom.png", "picture-1.png"] {
        assert_eq!(
            html.matches(&format!("src=\"cid:{picture}@letter-maker\""))
                .count(),
            1
        );
    }
    assert_eq!(parts[5].1, pdf);
    // The picture in the text is the one that the text names.
    assert_eq!(image::load_from_memory(&parts[4].1).unwrap().width(), 30);

    let page = letter.read("output/letter.html");
    assert_eq!(page.matches("src=\"data:image/png;base64,").count(), 3);
    assert!(!page.contains("src=\"top"));
    assert!(page.contains("Dear all,<br>we say thanks to Anna."));
}

#[test]
fn makes_only_what_the_letter_asks_for() {
    let letter = Letter::new(TEXT, json!({"layout": "side", "attach_pdf": true}));
    for (output, files) in [
        ("html", vec!["letter.html"]),
        ("pdf", vec!["letter.pdf"]),
        ("markdown", vec!["images", "letter.md"]),
        ("email", vec!["letter.eml", "letter.emltpl", "letter.html"]),
    ] {
        letter.set("letter.json", json!({"outputs": [output]}));
        letter.build();
        assert_eq!(letter.outputs(), files);
    }
    letter.set("letter.json", json!({"attach_pdf": false}));
    assert!(!letter.build().contains("PDF"));
    assert!(!letter.read("output/letter.eml").contains("application/pdf"));
}

#[test]
fn copies_the_pictures_of_a_markdown_file() {
    let letter = Letter::new(TEXT, json!({"outputs": ["markdown"]}));
    letter.write(
        "content.md",
        &format!("{}\n![](../sun.png)", letter.read("content.md")),
    );
    letter.build();
    assert_eq!(letter.read("output/letter.md"), letter.read("content.md"));
    assert_eq!(names(&letter.path("output/images")), ["sun.png"]);
    assert_eq!(letter.outputs(), ["images", "letter.md"]);
    assert!(!letter.path("sun.png").exists());
}

#[test]
fn stops_when_words_changed() {
    let letter = Letter::new(TEXT, json!({"outputs": ["html"]}));
    letter.write(
        "content.md",
        &letter.read("content.md").replace("Anna", "Paul"),
    );
    let error = letter.error();
    assert!(
        error.starts_with("ERROR: the words in content.md are not the words of the original:\n  after \"say thanks to\": original \"Anna.\", now \"Paul.\"\n"),
        "{error}"
    );
    assert!(!letter.path("output").exists());

    letter.set("letter.json", json!({"allow_text_changes": true}));
    assert!(letter.build().contains(
        "Words: changed, as allowed in letter.json\n  after \"say thanks to\": original \"Anna.\", now \"Paul.\"\n"
    ));
}

#[test]
fn warns_about_what_may_go_wrong() {
    // Too long for one page, even in the smallest text
    let text = format!(
        "See [Bild: sun] here \u{1f384}\n\n{}\n\nBye",
        "Many thanks. ".repeat(300)
    );
    let letter = Letter::new(&text, json!({}));
    letter.set(
        "theme/theme.json",
        json!({"colors": {"page": "#eeeeee", "paper": "#ffffff", "text": "#ffffff", "heading": "#000000"}}),
    );
    fs::copy(letter.path("images/sun.png"), letter.path("theme/wood.png")).unwrap();
    let slot = json!({"file": "wood.png"});
    letter.set(
        "theme/theme.json",
        json!({"images": {"top": slot, "bottom": slot}}),
    );
    letter.write("images/.hidden", "");
    letter.write("images/b.txt", "b");
    let stdout = letter.build();
    let warnings: Vec<&str> = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("WARNING: "))
        .collect();
    for (warning, start) in warnings.iter().zip([
        "the text color #ffffff is hard to read",
        "the picture note \"[Bild: sun]\" is inside other text",
        "the picture wood.png is only 30 pixels wide and will look blurred",
        "the picture wood.png is only 30 pixels wide",
        "the picture b.txt is not in the letter.",
        "the PDF fonts do not have these characters: \u{1f384}",
        "the PDF has 3 pages, but max_pages is 1.",
        "the email has no subject.",
    ]) {
        assert!(warning.starts_with(start), "{warning}");
    }
    assert_eq!(warnings.len(), 8, "{stdout}");
}

#[test]
fn reads_files_that_windows_programs_saved() {
    let letter = Letter::new(TEXT, json!({"outputs": ["html"]}));
    for file in ["letter.json", "content.md", "theme/theme.json"] {
        letter.write(file, &format!("\u{feff}{}", letter.read(file)));
    }
    for file in ["~$a.docx", "._a.txt"] {
        letter.write(&format!("input/{file}"), "x");
    }
    assert!(letter.build().starts_with("Words: the same"));
    fs::rename(letter.path("input/a.txt"), letter.path("input/~a.txt")).unwrap();
    assert!(letter.build().starts_with("Words: the same"));
}

#[test]
fn says_when_the_outputs_cannot_be_written() {
    let letter = Letter::new(TEXT, json!({"outputs": ["html"]}));
    letter.write("output", "a file");
    let error = letter.error();
    assert!(
        error.starts_with(
            "ERROR: cannot write to job/output. Close the files in it and build again: "
        ),
        "{error}"
    );
}

#[test]
fn says_which_file_to_correct() {
    let letter = Letter::new(TEXT, json!({"outputs": ["html"]}));
    let check = |expected: &str| {
        let error = letter.error();
        assert!(error.contains(expected), "{error}");
    };
    let content = letter.read("content.md");
    fs::create_dir(letter.path("output")).unwrap();
    letter.write("output/old.pdf", "old");
    letter.write("content.md", &content.replace("sun.png", "moon.png"));
    check("cannot find the picture job/images/moon.png. Files in that folder: sun.png");
    letter.write("content.md", &content);

    fs::rename(letter.path("input/a.txt"), letter.path("input/a.old")).unwrap();
    check("job/input does not hold the original text");
    fs::rename(letter.path("input/a.old"), letter.path("input/a.txt")).unwrap();

    fs::remove_file(letter.path("content.md")).unwrap();
    check("cannot read job/content.md");
    letter.write("content.md", &content);

    letter.set("theme/theme.json", json!({"images": {}}));
    check("the layout needs a picture \"top\", but theme.json has none under \"images\"");

    letter.set(
        "theme/theme.json",
        json!({"colors": {"page": "red", "paper": "#ffffff", "text": "#000000", "heading": "#000000"}}),
    );
    check(
        "job/theme/theme.json is not valid: the color \"page\" is \"red\", but it has to look like \"#1a2b3c\"",
    );
    letter.set("letter.json", json!({"language": "German"}));
    check(
        "job/letter.json is not valid: the language \"German\" has to be a code such as \"de\" or \"en-GB\"",
    );
    letter.set("letter.json", json!({"language": "de"}));

    letter.set("letter.json", json!({"outputs": []}));
    fs::remove_file(letter.path("theme/theme.json")).unwrap();
    check("job/theme/theme.json is missing. Copy one of the themes from the skill to job/theme");
    letter.write("theme/theme.json", &json!({"colors": {"page": "#000000", "paper": "#000000", "text": "#000000", "heading": "#000000"}, "font": "sans"}).to_string());
    check("\"outputs\" in letter.json is empty.");
    letter.write("letter.json", "{");
    check("job/letter.json is not valid");
    // The old files stay until the new ones are ready.
    assert_eq!(letter.outputs(), ["old.pdf"]);
}
