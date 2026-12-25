//! Fails when a Rust file is too long. The limits only stop the longest files. They are no size to aim for.
use std::{fs, path::Path};

/// Without the unit tests
const PRODUCTION_LINES: usize = 800;
const TEST_LINES: usize = 1500;

fn production_lines(code: &str) -> usize {
    let mut parts = code.split("\n#[cfg(test)]\nmod tests {");
    let before = parts.next().unwrap();
    // The unit tests end at the first brace that is not indented.
    let after = parts.filter_map(|tests| Some(tests.split_once("\n}\n")?.1));
    before.lines().count() + after.map(|code| code.lines().count()).sum::<usize>()
}

/// Every Rust file in the folder that is longer than the limit
fn too_long(folder: &Path, count: fn(&str) -> usize, limit: usize) -> Vec<String> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(too_long(&path, count, limit));
        } else if path.extension().is_some_and(|ending| ending == "rs") {
            let lines = count(&fs::read_to_string(&path).unwrap());
            if lines > limit {
                let path = path.display();
                found.push(format!(
                    "{path} has {lines} lines, but only {limit} are allowed."
                ));
            }
        }
    }
    found
}

#[test]
fn no_production_file_is_too_long() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let problems = too_long(&folder, production_lines, PRODUCTION_LINES);
    assert!(
        problems.is_empty(),
        "\n{}\nSplit each file by feature or responsibility. Don't just move lines into a file such as helpers2.\n",
        problems.join("\n")
    );
}

#[test]
fn no_test_file_is_too_long() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let problems = too_long(&folder, |code| code.lines().count(), TEST_LINES);
    assert!(
        problems.is_empty(),
        "\n{}\nIf a file covers several features, split it by feature. If it covers only one, don't split it, but raise TEST_LINES in tests/file_size.rs.\n",
        problems.join("\n")
    );
}

#[test]
fn counts_the_code_around_the_unit_tests() {
    let code = "fn a() {}\n\n#[cfg(test)]\nmod tests {\n    fn b() {\n    }\n}\nfn c() {}\n";
    assert_eq!(production_lines(code), 2);
}
