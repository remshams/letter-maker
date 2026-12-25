//! Fails when modules of the program depend on each other in a circle.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, mem,
    path::Path,
};

use proc_macro2::{TokenStream, TokenTree};

/// Every module except `main`, such as `crate::build::pdf`, with its code
fn modules(folder: &Path, parent: &str) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_stem().unwrap().to_str().unwrap();
        if path.is_dir() {
            found.extend(modules(&path, &format!("{parent}{name}::")));
        } else if path.extension().is_some_and(|ending| ending == "rs") && name != "main" {
            let module = match name {
                "mod" => parent.trim_end_matches("::").into(),
                _ => format!("{parent}{name}"),
            };
            found.insert(module, fs::read_to_string(&path).unwrap());
        }
    }
    found
}

fn parent(module: &str) -> &str {
    module.rsplit_once("::").map_or("", |(parent, _)| parent)
}

/// Every path in the code of a module. `use crate::{a, b::C}` gives `crate::a` and `crate::b::C`.
fn paths(code: TokenStream, prefix: &str, module: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut path = prefix.to_string();
    for token in code {
        let next = match token {
            // `pub(super)` uses nothing.
            TokenTree::Group(_) if path == "pub" => String::new(),
            TokenTree::Group(group) => {
                let prefix = if path.ends_with("::") { &path } else { "" };
                let inline_module = found.last().is_some_and(|word| word == "mod");
                let inside = format!("{module}::{path}");
                let module = if inline_module { &inside } else { module };
                found.extend(paths(group.stream(), prefix, module));
                String::new()
            }
            TokenTree::Punct(sign) if sign.as_char() == ':' || path.ends_with("::") => {
                path.push(sign.as_char());
                continue;
            }
            TokenTree::Punct(sign) if sign.as_char() == ',' => prefix.into(),
            TokenTree::Ident(name) if path.ends_with("::") && name == "super" => {
                path = parent(path.trim_end_matches("::")).into();
                continue;
            }
            TokenTree::Ident(name) if path.ends_with("::") => {
                path.push_str(&name.to_string());
                continue;
            }
            TokenTree::Ident(name) if name == "super" => parent(module).into(),
            TokenTree::Ident(name) => name.to_string(),
            _ => String::new(),
        };
        found.push(mem::replace(&mut path, next));
    }
    found.push(path);
    // Only the start of the paths in a group: `crate::a::{b, c}` does not use `crate::a`.
    found.retain(|path| !path.ends_with("::"));
    found
}

/// The modules that use each other in a circle, and those between two circles
fn circle(modules: &BTreeMap<String, String>) -> Vec<&String> {
    let mut uses: BTreeMap<&String, BTreeSet<&String>> = BTreeMap::new();
    for (module, code) in modules {
        // `crate::a::b::C` leads to the module `crate::a::b`, not to `crate::a`.
        let named = paths(code.parse().unwrap(), "", module);
        let named = named.iter().filter_map(|path| {
            let leads_to = |other: &&String| format!("{path}::").starts_with(&format!("{other}::"));
            modules.keys().filter(leads_to).max_by_key(|m| m.len())
        });
        let others = named.filter(|other| *other != module);
        uses.entry(module).or_default().extend(others);
        // A module uses the modules in its folder, because it declares them.
        if let Some((folder, _)) = modules.get_key_value(parent(module)) {
            uses.entry(folder).or_default().insert(module);
        }
    }
    // Take away the modules at both ends until only circles are left.
    loop {
        let names: BTreeSet<&String> = uses.keys().copied().collect();
        uses.retain(|_, others| !others.is_disjoint(&names));
        let used: BTreeSet<&String> = uses.values().flatten().copied().collect();
        uses.retain(|module, _| used.contains(module));
        if uses.len() == names.len() {
            return names.into_iter().collect();
        }
    }
}

#[test]
fn modules_form_no_circle() {
    let modules = modules(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        "crate::",
    );
    assert!(
        modules.contains_key("crate::build::pdf"),
        "found no modules"
    );
    let circle = circle(&modules);
    assert!(
        circle.is_empty(),
        "these modules use each other in a circle: {circle:?}. Move what they share to a module that uses none of them."
    );
}

#[test]
fn finds_only_circles() {
    let check = |files: &[(&str, &str)]| -> Vec<String> {
        let files = files
            .iter()
            .map(|(module, code)| (format!("crate::{module}"), code.to_string()));
        let files = files.collect();
        let circle = circle(&files).into_iter();
        circle.map(|m| m.replacen("crate::", "", 1)).collect()
    };
    let none = [""; 0];

    let shared = "// crate::a\nfn f() { g(\"crate::a\", crate::c::x) }";
    let line = [
        ("a", "use crate::{b, c::X};"),
        ("b", "use crate::c;"),
        ("c", shared),
    ];
    assert_eq!(check(&line), none);
    let round = [
        ("a", "use crate::{x::Y, b::{self, Z}};"),
        ("b", "fn f() { g!(1, crate::c::h()) }"),
        ("c", "use crate::{d, a as other};"),
        ("d", ""),
    ];
    assert_eq!(check(&round), ["a", "b", "c"]);

    for code in ["use crate::a::{c::X, d,};", "use super::{c, d::{X, Y}};"] {
        let folder = [("a", ""), ("a::b", code), ("a::c", ""), ("a::d", "")];
        assert_eq!(check(&folder), none, "{code}");
    }

    // `super` is the module around the code, also in unit tests.
    let tests = "mod tests { use super::*; fn f() { super::g() } }";
    for code in [tests, "pub(super) fn f() {}", "use super::super::d::X;"] {
        let folder = [
            ("a", ""),
            ("a::b", "use crate::a::c::X;"),
            ("a::c", code),
            ("d", ""),
        ];
        assert_eq!(check(&folder), none, "{code}");
    }
    for code in [
        "use super::*;",
        "use super::X;",
        "use crate::a::{X};",
        "use crate::{a::*};",
    ] {
        assert_eq!(check(&[("a", ""), ("a::b", code)]), ["a", "a::b"], "{code}");
    }
    let tests = "mod tests { use super::super::b::X; }";
    for code in ["use super::b;", "use super::{b::X};", tests] {
        assert_eq!(
            check(&[("a", code), ("b", "use super::a;")]),
            ["a", "b"],
            "{code}"
        );
        let folder = [("f::a", code), ("f::b", "use super::a;")];
        assert_eq!(check(&folder), ["f::a", "f::b"], "{code}");
    }
}
