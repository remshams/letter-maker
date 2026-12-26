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
        if line.is_empty() || line.starts_with("subgraph ") || line == "end" {
            continue;
        }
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

/// A module by its path from the root of the crate, such as `["build", "pdf"]`. `main.rs` is the root.
type Module = Vec<String>;

/// The name of a module in the diagram: the last part of its path
fn name(module: &[String]) -> String {
    module.last().map_or("main", String::as_str).into()
}

/// Every module of the program with its code. `a.rs` and `a/mod.rs` are `a`, `a/b.rs` is `a::b`.
fn files(folder: &Path, parent: &[String]) -> Vec<(Module, String)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let stem = path.file_stem().unwrap().to_str().unwrap();
        let mut module = parent.to_vec();
        if !(stem == "mod" || parent.is_empty() && stem == "main") {
            module.push(stem.into());
        }
        if path.is_dir() {
            found.extend(files(&path, &module));
        } else if path.extension().is_some_and(|ending| ending == "rs") {
            found.push((module, fs::read_to_string(&path).unwrap()));
        }
    }
    found
}

fn is_colons(tokens: &[TokenTree], i: usize) -> bool {
    let colon = |i: usize| matches!(tokens.get(i), Some(TokenTree::Punct(p)) if p.as_char() == ':');
    colon(i) && colon(i + 1)
}

/// Every path in the code, such as `crate::a::B` or `b::c`. `use a::{b, c::d}` gives `a::b` and `a::c::d`.
/// Tokens leave out comments and strings, but keep macros and tests. Inside `{}` after `::`, a name alone is a path too.
fn paths(source: TokenStream, shortest: usize) -> Vec<Vec<String>> {
    let tokens: Vec<TokenTree> = source.into_iter().collect();
    let mut found = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let token = &tokens[i];
        i += 1;
        let TokenTree::Ident(first) = token else {
            if let TokenTree::Group(group) = token {
                found.extend(paths(group.stream(), 2));
            }
            continue;
        };
        let mut path = vec![first.to_string()];
        while is_colons(&tokens, i) {
            i += 3;
            match &tokens[i - 1] {
                TokenTree::Group(group) => {
                    let inner = paths(group.stream(), 1).into_iter();
                    found.extend(inner.map(|inner| [path.clone(), inner].concat()));
                    path.clear();
                }
                next => path.push(next.to_string()),
            }
        }
        if path.len() >= shortest {
            found.push(path);
        }
    }
    found
}

/// The module of the program that a path in `from` leads to, if it leads to another one.
/// A path starts at the root with `crate`, else at `from`, at its parent after `use super::*`, or at the root after `use crate::a`.
/// Items in `main` count as no module: `crate::{a as b}` would else lead to `main` through `as` and `b`.
fn target(modules: &BTreeSet<Module>, from: &[String], path: &[String]) -> Option<Module> {
    assert!(
        path[0] != "super" || path[1] == "*",
        "the module {} has a path that starts with super::. Write it with crate:: instead, so that the test can follow it. Only super::* is allowed.",
        name(from)
    );
    let found = match path[0].as_str() {
        "crate" => deepest(modules, &[], &path[1..]),
        "self" => deepest(modules, from, &path[1..]),
        _ => {
            let parent = &from[..from.len().saturating_sub(1)];
            let starts = [from, parent, &[]];
            let found = starts
                .iter()
                .map(|start| (start.len(), deepest(modules, start, path)));
            found
                .filter(|(start, found)| found.len() > *start)
                .map(|(_, found)| found)
                .next()
                .unwrap_or_default()
        }
    };
    (found != from && !found.is_empty()).then_some(found)
}

/// The last module on the way from `start` along `path`
fn deepest(modules: &BTreeSet<Module>, start: &[String], path: &[String]) -> Module {
    let mut found = start.to_vec();
    for part in path {
        found.push(part.clone());
        if !modules.contains(&found) {
            found.pop();
            break;
        }
    }
    found
}

fn actual(files: &[(Module, String)]) -> Uses {
    let modules: BTreeSet<Module> = files.iter().map(|(module, _)| module.clone()).collect();
    let mut uses = Uses::new();
    for module in &modules {
        let name = name(module);
        assert!(
            !uses.contains_key(&name),
            "two modules are called {name}. Rename one, so that the diagram in {DOCUMENT} can tell them apart."
        );
        uses.insert(name, BTreeSet::new());
    }
    for (module, source) in files {
        let paths = paths(source.parse().unwrap(), 2);
        let targets = paths
            .iter()
            .filter_map(|path| target(&modules, module, path));
        uses.get_mut(&name(module))
            .unwrap()
            .extend(targets.map(|to| name(&to)));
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
    let actual = actual(&files(&root.join("src"), &[]));
    let problems = problems(&allowed(&document), &actual);
    assert!(problems.is_empty(), "\n{}\n", problems.join("\n"));
}

#[test]
fn names_only_files_that_exist() {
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
}

/// A module from its path in a test, such as `a::b`
fn module(path: &str) -> Module {
    path.split("::")
        .filter(|part| *part != "main")
        .map(String::from)
        .collect()
}

/// The first words of each problem in a program with these files and this diagram
fn check(diagram: &str, files: &[(&str, &str)]) -> Vec<String> {
    let document = format!("## Modules and dependencies\nflowchart TD\n{diagram}\n```");
    let files: Vec<_> = files
        .iter()
        .map(|(path, source)| (module(path), source.to_string()))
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
fn finds_the_modules_in_every_kind_of_path() {
    let source = r#"
        use crate::{a, b::{self, x}, c::Y as Z, d::e::{f, g::h}};
        pub(crate) use crate :: i;
        // crate::comment
        fn f() { println!("crate::text {}", crate::j::Z); std::k(); }
        mod tests { use super::*; use crate::l::{h}; m::n(); self::o::p(); }
        use crate::{q as r, s::T as U};
    "#;
    let names = [
        "main", "a", "b", "c", "d", "d::e", "d::e::g", "i", "j", "l", "q", "s", "x", "x::m", "x::o",
    ];
    let modules: BTreeSet<Module> = names.iter().map(|name| module(name)).collect();
    let mut found: Vec<_> = paths(source.parse().unwrap(), 2)
        .iter()
        .filter_map(|path| target(&modules, &module("x"), path))
        .map(|module| module.join("::"))
        .collect();
    found.sort();
    found.dedup();
    let expected = [
        "a", "b", "c", "d::e", "d::e::g", "i", "j", "l", "q", "s", "x::m", "x::o",
    ];
    assert_eq!(found, expected);
}

#[test]
fn leads_to_the_deepest_module_but_not_back() {
    let modules: BTreeSet<Module> = ["main", "a", "a::b", "a::c", "c"]
        .iter()
        .map(|name| module(name))
        .collect();
    let target =
        |from: &str, path: &str| target(&modules, &module(from), &module(path)).map(|m| name(&m));
    assert_eq!(target("main", "a::b::f"), Some("b".into()));
    assert_eq!(target("a", "b::f"), Some("b".into()));
    assert_eq!(target("a::b", "crate::a::f"), Some("a".into()));
    assert_eq!(target("a", "crate::f"), None);
    assert_eq!(target("a", "crate::a::f"), None);
    assert_eq!(target("main", "crate::f"), None);
    assert_eq!(target("a::b", "a::f"), Some("a".into()));
    assert_eq!(target("a", "std::f"), None);
    // After `use super::*`, a module can name the modules beside it.
    assert_eq!(target("a::b", "c::f"), Some("c".into()));
}

#[test]
#[should_panic(expected = "the module a has a path that starts with super::")]
fn does_not_accept_paths_that_it_cannot_follow() {
    check("a[\"a\"]", &[("a", "mod tests { use super::{b}; }")]);
}

#[test]
#[should_panic(expected = "two modules are called b")]
fn needs_a_new_name_for_every_module() {
    check("", &[("a::b", ""), ("c::b", "")]);
}

#[test]
fn finds_the_module_of_each_file() {
    let folder = tempfile::tempdir().unwrap();
    fs::create_dir_all(folder.path().join("b/c")).unwrap();
    for name in [
        "main.rs",
        "a.rs",
        "b/mod.rs",
        "b/main.rs",
        "b/c/d.rs",
        "b/page.typ",
        ".hidden",
    ] {
        fs::write(folder.path().join(name), "").unwrap();
    }
    let mut modules: Vec<_> = files(folder.path(), &[])
        .into_iter()
        .map(|file| file.0.join("::"))
        .collect();
    modules.sort();
    assert_eq!(modules, ["", "a", "b", "b::c::d", "b::main"]);
}

#[test]
fn finds_every_difference() {
    let boxes = "a[\"a\"]\n b[\"b\"]\n c[\"c\"]\n main[\"m\"]\n";
    let right =
        format!("{boxes} subgraph feature [\"A feature\"]\n main --> a & b\n a --> c\n end");
    let main = ("main", "fn main() { run(a::f, &b::f) }");
    let files = [main, ("a", "use c::x;"), ("a::c", ""), ("b", "")];
    assert!(check(&right, &files).is_empty());
    let wrong = format!("{boxes} main --> a\n a --> b & c");
    assert_eq!(
        check(&wrong, &files),
        ["it shows that a uses b", "main uses b"]
    );

    let files = [main, ("a", "use crate::b;"), ("a::c", ""), ("b", "")];
    assert_eq!(
        check(&right, &files),
        ["a uses b", "it shows that a uses c"]
    );

    let files = [main, ("a", "use c::x;"), ("a::c", ""), ("b", ""), ("d", "")];
    assert_eq!(check(&right, &files), ["it has no box for d"]);
    let files = [main, ("a", "use c::x;"), ("a::c", ""), ("b", "")];
    let more = format!("{right}\n d[\"d\"]");
    assert_eq!(check(&more, &files), ["it has a box for d"]);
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
