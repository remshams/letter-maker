//! Compares the modules that each module names with the module diagram in the architecture document.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use proc_macro2::{TokenStream, TokenTree};

type Uses = BTreeMap<String, BTreeSet<String>>;

const DOCUMENT: &str = "docs/architecture/architecture.md";

fn is_name(text: &str) -> bool {
    text.chars().all(|c| c.is_alphanumeric() || c == '_') && !text.is_empty()
}

/// Every box of the first diagram in the section about modules, with its arrows
fn allowed(document: &str) -> Uses {
    let (_, section) = document.split_once("## Modules and dependencies").unwrap();
    let (_, diagram) = section.split_once("flowchart TD\n").unwrap();
    let (diagram, _) = diagram.split_once("```").unwrap();
    let mut uses = Uses::new();
    for line in diagram.lines().map(str::trim) {
        if let Some((name, _)) = line.split_once("[\"") {
            uses.entry(name.into()).or_default();
            continue;
        }
        let (from, to) = line.split_once(" --> ").unwrap_or_default();
        let to: Vec<&str> = to.split(" & ").collect();
        assert!(
            is_name(from) && to.iter().all(|name| is_name(name)),
            "the test cannot read \"{line}\" in {DOCUMENT}. Write it like: a --> b & c"
        );
        let to = to.into_iter().map(String::from);
        uses.entry(from.into()).or_default().extend(to);
    }
    uses
}

/// The files of the program and the module that each one belongs to: `a.rs` and `a/b.rs` both belong to `a`.
fn files(folder: &Path, module: Option<&str>) -> Vec<(String, String)> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let stem = path.file_stem().unwrap().to_str().unwrap();
        let module = module.unwrap_or(stem);
        if path.is_dir() {
            files.extend(self::files(&path, Some(module)));
        } else if path.extension().is_some_and(|ending| ending == "rs") {
            files.push((module.into(), fs::read_to_string(&path).unwrap()));
        }
    }
    files
}

/// The names after `crate::`, as in `crate::a` and `crate::{a, b::c}`. `main` names modules without `crate`.
/// Tokens leave out comments and strings, but keep macros and tests.
fn named(source: TokenStream, in_main: bool) -> BTreeSet<String> {
    let tokens: Vec<TokenTree> = source.into_iter().collect();
    let text = |i: usize| tokens.get(i).map(ToString::to_string).unwrap_or_default();
    let mut found = BTreeSet::new();
    for (i, token) in tokens.iter().enumerate() {
        if let TokenTree::Group(group) = token {
            found.extend(named(group.stream(), in_main));
        }
        if text(i + 1) != ":" || text(i + 2) != ":" {
            continue;
        }
        match text(i).as_str() {
            "crate" => found.extend(firsts(&tokens[i + 3])),
            // `use super::*` in unit tests names nothing. Other paths could lead to any module.
            "super" if text(i + 3) == "*" => {}
            name if in_main || name == "super" => {
                found.insert(name.into());
            }
            _ => {}
        }
    }
    found
}

/// The first name of each path in `{a, b::c}`, or the name itself
fn firsts(token: &TokenTree) -> Vec<String> {
    let TokenTree::Group(group) = token else {
        return vec![token.to_string()];
    };
    let tokens: Vec<String> = group.stream().into_iter().map(|t| t.to_string()).collect();
    let paths = tokens.split(|token| token == ",");
    paths.filter_map(|path| path.first().cloned()).collect()
}

fn actual(files: &[(String, String)]) -> Uses {
    let mut uses = Uses::new();
    for (module, _) in files {
        uses.insert(module.clone(), BTreeSet::new());
    }
    let modules: BTreeSet<String> = uses.keys().cloned().collect();
    for (module, source) in files {
        let mut found = named(source.parse().unwrap(), module == "main");
        assert!(
            !found.contains("super"),
            "the module {module} has a path that starts with super::. Write it with crate:: instead, so that the test can follow it. Only super::* is allowed."
        );
        found.retain(|name| modules.contains(name) && name != module);
        uses.get_mut(module).unwrap().extend(found);
    }
    uses
}

/// What is wrong, and what to do about it
fn problems(allowed: &Uses, actual: &Uses) -> Vec<String> {
    let mut problems = Vec::new();
    for (name, uses) in actual {
        let Some(allowed) = allowed.get(name) else {
            problems.push(format!("{DOCUMENT} has no box for {name}. Add it."));
            continue;
        };
        for other in uses.difference(allowed) {
            problems.push(format!("{name} uses {other}, but {DOCUMENT} does not allow it. Move the code to the module that owns it. Only if the dependency is right, add the arrow."));
        }
        for other in allowed.difference(uses) {
            problems.push(format!(
                "{DOCUMENT} shows that {name} uses {other}, but it does not. Remove the arrow."
            ));
        }
    }
    for name in allowed.keys().filter(|name| !actual.contains_key(*name)) {
        problems.push(format!(
            "{DOCUMENT} has a box for {name}, but src/ does not. Remove it."
        ));
    }
    let circle = circle(actual.clone());
    if !circle.is_empty() {
        problems.push(format!("these modules use each other in a circle: {}. Move what they share to a module that uses none of them.", circle.join(", ")));
    }
    problems
}

/// Takes away the modules at both ends until only circles, and what lies between them, are left.
fn circle(mut uses: Uses) -> Vec<String> {
    loop {
        let count = uses.len();
        let names: BTreeSet<String> = uses.keys().cloned().collect();
        uses.retain(|_, others| !others.is_disjoint(&names));
        let used: BTreeSet<String> = uses.values().flatten().cloned().collect();
        uses.retain(|name, _| used.contains(name));
        if uses.len() == count {
            return names.into_iter().collect();
        }
    }
}

#[test]
fn modules_follow_the_diagram() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let document = fs::read_to_string(root.join(DOCUMENT)).unwrap();
    for path in document
        .split("<br>")
        .filter(|part| part.starts_with("src/"))
    {
        assert!(
            root.join(path).exists(),
            "{DOCUMENT} names {path}, but it does not exist. Correct the path."
        );
    }
    let actual = actual(&files(&root.join("src"), None));
    let problems = problems(&allowed(&document), &actual);
    assert!(problems.is_empty(), "\n{}\n", problems.join("\n"));
}

/// The first words of each problem in a program with these files and this diagram
fn check(diagram: &str, files: &[(&str, &str)]) -> Vec<String> {
    let document = format!("## Modules and dependencies\nflowchart TD\n{diagram}\n```");
    let files: Vec<_> = files
        .iter()
        .map(|(name, source)| (name.to_string(), source.to_string()))
        .collect();
    problems(&allowed(&document), &actual(&files))
        .iter()
        .map(|problem| {
            let problem = problem.replace(DOCUMENT, "it");
            problem.split([',', '.']).next().unwrap().to_string()
        })
        .collect()
}

#[test]
fn finds_modules_in_every_kind_of_path() {
    let source = r#"
        use crate::{a, b::{self, x}, c::Y as Z};
        pub(crate) use crate :: d;
        // crate::comment
        fn f() { println!("crate::text {}", crate::e::Z); std::g(); }
        mod tests { use super::*; use crate::f::{h}; }
    "#;
    let found = named(source.parse().unwrap(), false);
    assert_eq!(Vec::from_iter(found), ["a", "b", "c", "d", "e", "f"]);
}

#[test]
#[should_panic(expected = "the module a has a path that starts with super::")]
fn does_not_accept_paths_that_it_cannot_follow() {
    check("a[\"a\"]", &[("a", "mod tests { use super::{b}; }")]);
}

#[test]
fn counts_a_folder_as_one_module() {
    let folder = tempfile::tempdir().unwrap();
    fs::create_dir_all(folder.path().join("b/c")).unwrap();
    for name in [
        "a.rs",
        "b.rs",
        "b/mod.rs",
        "b/c/d.rs",
        "b/page.typ",
        ".hidden",
    ] {
        fs::write(folder.path().join(name), "").unwrap();
    }
    let mut modules: Vec<_> = files(folder.path(), None)
        .into_iter()
        .map(|file| file.0)
        .collect();
    modules.sort();
    assert_eq!(modules, ["a", "b", "b", "b"]);
}

#[test]
fn finds_every_difference() {
    let boxes = "a[\"a\"]\n b[\"b\"]\n main[\"m\"]\n";
    let files = [
        ("main", "fn main() { run(a::f, &b::f) }"),
        ("a", ""),
        ("b", ""),
    ];
    let right = format!("{boxes} main --> a\n main --> b");
    assert!(check(&right, &files).is_empty());
    assert_eq!(
        check(&format!("{boxes} main --> a\n a --> b"), &files),
        ["it shows that a uses b", "main uses b"]
    );
    // The second file belongs to a folder of the same module.
    let files = [
        files[0],
        ("a", "use crate::a::x;"),
        ("a", "use crate::b;"),
        files[2],
    ];
    assert_eq!(check(&right, &files), ["a uses b"]);
    let more = [&files[..], &[("c", "")]].concat();
    assert_eq!(check(&right, &more), ["a uses b", "it has no box for c"]);
    assert_eq!(
        check(&format!("{right}\n a --> b\n d[\"d\"]"), &files),
        ["it has a box for d"]
    );
}

#[test]
fn names_only_the_modules_of_a_circle() {
    let uses = |arrows: &[(&str, &str)]| {
        let mut uses = Uses::new();
        for (from, to) in arrows {
            uses.entry(to.to_string()).or_default();
            uses.entry(from.to_string())
                .or_default()
                .insert(to.to_string());
        }
        uses
    };
    let line = [("main", "a"), ("a", "b"), ("main", "b")];
    assert!(circle(uses(&line)).is_empty());
    let round = [&line[..], &[("b", "c"), ("c", "a"), ("c", "d")]].concat();
    assert_eq!(circle(uses(&round)), ["a", "b", "c"]);
}

#[test]
#[should_panic(expected = "the test cannot read \"a -.-> b\"")]
fn does_not_accept_arrows_that_it_cannot_read() {
    check("a[\"a\"]\n a -.-> b", &[]);
}
