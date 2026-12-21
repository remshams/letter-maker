//! Runs `letter-maker import` as an agent would.
use std::{fs, path::Path, process::Command};

/// Runs the program in `folder` and returns its exit code, stdout and stderr.
fn run(folder: &Path, arguments: &[&str]) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_letter-maker"))
        .args(arguments)
        .current_dir(folder)
        .output()
        .unwrap();
    (
        output.status.code().unwrap(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn starts_a_job() {
    let folder = tempfile::tempdir().unwrap();
    let text = "Betreff: Unser Fest\n\nHallo und willkommen, wir feiern die Ernte.\n\n[Bild: a]\n[Bild: c.jpg]\n\nBis bald [Bild: a] dann";
    fs::write(folder.path().join("brief.txt"), text).unwrap();
    fs::write(folder.path().join("a.jpg"), "a").unwrap();
    fs::write(folder.path().join("b.jpg"), "b").unwrap();
    let import = ["import", "brief.txt", "a.jpg", "b.jpg", "--job", "job"];

    let (code, stdout, stderr) = run(folder.path(), &import);
    assert_eq!((code, stderr.as_str()), (0, ""));
    let expected = "Wrote job/content.md
Wrote job/letter.json
Words: 12
Subject: Unser Fest
Pictures in job/images:
  a.jpg
  b.jpg (not in the text)
WARNING: the text names the picture images/c.jpg, but it was not supplied. Copy it into job/images and correct its name in content.md, or remove it there.
WARNING: the picture note \"[Bild: a]\" is inside other text and stays there as words. It needs a line of its own. Correct the text file and import it again into a new folder.
Next: put a theme into job/theme and run build.
";
    assert_eq!(stdout, expected);

    let job = folder.path().join("job");
    assert_eq!(
        fs::read_to_string(job.join("content.md")).unwrap(),
        "Hallo und willkommen, wir feiern die Ernte.\n\n![](images/a.jpg \"medium centered\")\n\n![](images/c.jpg \"medium centered\")\n\nBis bald \\[Bild: a\\] dann\n"
    );
    assert_eq!(
        fs::read_to_string(job.join("input/brief.txt")).unwrap(),
        text
    );
    assert_eq!(fs::read_to_string(job.join("images/b.jpg")).unwrap(), "b");
    let letter: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(job.join("letter.json")).unwrap()).unwrap();
    assert_eq!(
        letter,
        serde_json::json!({
            "subject": "Unser Fest",
            "language": "de",
            "outputs": ["email", "pdf"],
            "layout": "top-bottom",
            "attach_pdf": false,
            "max_pages": 1,
            "allow_text_changes": false
        })
    );

    let (code, stdout, stderr) = run(folder.path(), &import);
    assert_eq!((code, stdout.as_str()), (1, ""));
    assert_eq!(
        stderr,
        "ERROR: job already holds a letter. Choose a new folder with --job.\n"
    );
}

#[test]
fn takes_the_pictures_out_of_a_word_file() {
    use std::io::Write;
    let folder = tempfile::tempdir().unwrap();
    let mut zip = zip::ZipWriter::new(fs::File::create(folder.path().join("a.docx")).unwrap());
    for (name, content) in [
        (
            "word/document.xml",
            r#"<w:document xmlns:w="w" xmlns:r="r"><w:body><w:p><w:r><w:t>Hi</w:t><w:blip r:embed="p1"/></w:r></w:p><w:tbl/></w:body></w:document>"#,
        ),
        (
            "word/_rels/document.xml.rels",
            r#"<r><p Id="p1" Target="media/sun.png"/></r>"#,
        ),
        ("word/media/sun.png", "sun"),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        write!(zip, "{content}").unwrap();
    }
    zip.finish().unwrap();

    let (code, stdout, _) = run(folder.path(), &["import", "a.docx", "--job", "job"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("Subject: none found, set it in letter.json\n"));
    assert!(stdout.contains("Pictures in job/images:\n  sun.png\n"));
    assert!(stdout.contains("WARNING: a table was imported as single paragraphs\n"));
    let picture = folder.path().join("job/images/sun.png");
    assert_eq!(fs::read_to_string(&picture).unwrap(), "sun");

    let picture = picture.to_str().unwrap();
    let (code, _, stderr) = run(folder.path(), &["import", "a.docx", picture, "--job", "b"]);
    assert_eq!(code, 1);
    assert!(stderr.starts_with("ERROR: two pictures have the name sun.png."));
}

#[test]
fn keeps_files_that_are_already_in_the_job() {
    let folder = tempfile::tempdir().unwrap();
    let job = folder.path().join("job");
    fs::create_dir_all(job.join("input")).unwrap();
    fs::create_dir_all(job.join("images")).unwrap();
    fs::write(job.join("input/a.txt"), "Hi").unwrap();
    fs::write(job.join("images/b.jpg"), "b").unwrap();
    let files = ["job/input/a.txt", "job/images/b.jpg"];
    let (code, ..) = run(
        folder.path(),
        &["import", files[0], files[1], "--job", "job"],
    );
    assert_eq!(code, 0);
    let read = |file: &str| fs::read_to_string(folder.path().join(file)).unwrap();
    assert_eq!(files.map(read), ["Hi", "b"]);
}

#[test]
fn stops_when_two_pictures_have_the_same_name() {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("a.txt"), "Hi").unwrap();
    fs::create_dir(folder.path().join("c")).unwrap();
    for file in ["a.jpg", "B.jpg", "c/b.jpg"] {
        fs::write(folder.path().join(file), file).unwrap();
    }
    let arguments = [
        "import", "a.txt", "a.jpg", "B.jpg", "c/b.jpg", "--job", "job",
    ];
    let (code, _, stderr) = run(folder.path(), &arguments);
    assert_eq!(code, 1);
    assert_eq!(
        stderr,
        "ERROR: two pictures have the name b.jpg. If they are the same, for example because the Word file holds it too, leave one out. Otherwise rename one, also in the text.\n"
    );
}

#[test]
fn says_what_is_missing() {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("a.txt"), "Hi").unwrap();
    let (code, _, stderr) = run(
        folder.path(),
        &["import", "a.txt", "no.jpg", "--job", "job"],
    );
    assert_eq!(code, 1);
    assert_eq!(stderr, "ERROR: cannot find the picture no.jpg\n");
    assert!(!folder.path().join("job").exists());

    let (code, stdout, _) = run(folder.path(), &["import", "a.txt", "--job", "job"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("Pictures in job/images: none\n"));
}
