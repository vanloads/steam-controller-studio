//! The icon font (app/ui/vendor/fonts/material-symbols-rounded.woff2) is a subset: it only has
//! the Material Symbols the app uses (scripts/icons/used-icons.txt). This test fails when the UI
//! or the Rust side names an icon that is not in the subset, so it would show as plain text.
//!
//! It finds icon names the broad way: every lowercase word that is a whole quoted string
//! ("home", 'home', `home`) or a whole text node (>home<) in app/ui (not vendor/ or the untracked archive/) and
//! app/src-tauri/src, and that is a real Material Symbols name (scripts/icons/all-names.txt,
//! from the full font). That catches HTML, JS literals, CSS `content:` and Rust catalogs alike.
//!
//! Fix a failure: add the names to scripts/icons/used-icons.txt (or run this test with
//! SCS_WRITE_ICONS=1 to rewrite it from the scan), then `python ../steam-controller-studio-rnd/scripts/icons/build.py`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Names from a list file: one per line, `#` comments and blank lines skipped.
fn read_list(p: &Path) -> BTreeSet<String> {
    let text = fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    text.lines().map(|l| l.split('#').next().unwrap().trim()).filter(|l| !l.is_empty()).map(String::from).collect()
}

fn walk(dir: &Path, exts: &[&str], skip: &[&str], out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        if p.is_dir() {
            if !skip.contains(&name.as_str()) {
                walk(&p, exts, skip, out);
            }
        } else if p.extension().is_some_and(|x| exts.contains(&x.to_string_lossy().as_ref())) {
            out.push(p);
        }
    }
}

/// Every `[a-z0-9_]+` word that is a whole quoted string or a whole (trimmed) text node.
fn candidates(text: &str, out: &mut BTreeSet<String>) {
    let b = text.as_bytes();
    let word = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_';
    let mut i = 0;
    while i < b.len() {
        if !word(b[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && word(b[i]) {
            i += 1;
        }
        // a word glued to letters/other identifier chars on either side is part of something longer
        let before = b[..start].iter().rev().find(|c| !c.is_ascii_whitespace()).copied();
        let after = b[i..].iter().find(|c| !c.is_ascii_whitespace()).copied();
        let tight_before = start > 0 && matches!(b[start - 1], b'"' | b'\'' | b'`');
        let tight_after = i < b.len() && matches!(b[i], b'"' | b'\'' | b'`');
        let quoted = tight_before && tight_after;
        let text_node = before == Some(b'>') && after == Some(b'<');
        if quoted || text_node {
            out.insert(text[start..i].to_string());
        }
    }
}

/// Icon names the app's sources use.
fn scan() -> BTreeSet<String> {
    let root = repo();
    let all = read_list(&root.join("scripts/icons/all-names.txt"));
    let mut files = Vec::new();
    walk(&root.join("app/ui"), &["js", "mjs", "html", "css"], &["vendor", "archive"], &mut files);
    walk(&root.join("app/src-tauri/src"), &["rs"], &[], &mut files);
    let mut words = BTreeSet::new();
    for f in &files {
        candidates(&fs::read_to_string(f).unwrap_or_else(|e| panic!("{}: {e}", f.display())), &mut words);
    }
    words.into_iter().filter(|w| all.contains(w)).collect()
}

/// FNV-1a 64 (the same in scripts/icons/build.py): ties subset.lock to the exact font and list.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

#[test]
fn every_icon_the_app_names_is_in_the_font_subset() {
    let root = repo();
    let used_path = root.join("scripts/icons/used-icons.txt");
    let found = scan();
    assert!(found.len() > 50, "the scan found only {} icon names: is scripts/icons/all-names.txt there?", found.len());
    if std::env::var_os("SCS_WRITE_ICONS").is_some() {
        let mut s = String::from("# Material Symbols the app uses (kept in the subset font). Written by\n# `SCS_WRITE_ICONS=1 cargo test -p studio --test icons`; add names by hand too if needed.\n# Then run `python ../steam-controller-studio-rnd/scripts/icons/build.py`.\n");
        for n in &found {
            s.push_str(n);
            s.push('\n');
        }
        fs::write(&used_path, s).unwrap();
    }
    let used = read_list(&used_path);
    let missing: Vec<_> = found.difference(&used).collect();
    assert!(
        missing.is_empty(),
        "icons used by the app but missing from the subset font (they would show as text): {missing:?}\n\
         Add them to scripts/icons/used-icons.txt (or run this test with SCS_WRITE_ICONS=1), then run \
         `python ../steam-controller-studio-rnd/scripts/icons/build.py`."
    );
}

#[test]
fn subset_font_was_built_from_the_used_list() {
    let root = repo();
    let used = read_list(&root.join("scripts/icons/used-icons.txt"));
    let font = fs::read(root.join("app/ui/vendor/fonts/material-symbols-rounded.woff2")).unwrap();
    let lock = fs::read_to_string(root.join("scripts/icons/subset.lock")).unwrap();
    let field = |k: &str| {
        lock.lines().find_map(|l| l.strip_prefix(k).and_then(|r| r.strip_prefix('='))).map(str::trim).unwrap_or_else(|| panic!("subset.lock has no {k}"))
    };
    // The names are hashed sorted and joined by newlines, as build.py does.
    let names = used.iter().map(String::as_str).collect::<Vec<_>>().join("\n");
    let want = format!("font_bytes={} font_fnv={:016x} names_fnv={:016x}", font.len(), fnv(&font), fnv(names.as_bytes()));
    let have = format!("font_bytes={} font_fnv={} names_fnv={}", field("font_bytes"), field("font_fnv"), field("names_fnv"));
    assert_eq!(
        have, want,
        "the subset font or scripts/icons/used-icons.txt changed without a rebuild: run `python ../steam-controller-studio-rnd/scripts/icons/build.py`"
    );
    // The UI's own copy of the list (fallback for saved icons that are not in the font).
    let js = fs::read_to_string(root.join("app/ui/vendor/fonts/material-symbols-rounded.names.js")).unwrap();
    let js_names: BTreeSet<String> = js
        .split('"')
        .nth(1)
        .expect("names.js has no quoted list")
        .split(' ')
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    assert_eq!(js_names, used, "material-symbols-rounded.names.js is stale: run `python ../steam-controller-studio-rnd/scripts/icons/build.py`");
}

#[test]
fn candidates_finds_quoted_words_and_text_nodes() {
    let mut s = BTreeSet::new();
    candidates(r#"<span class="icon">play_arrow</span> x = 'home'; y = `stop`; ("left_panel_open", "a b") ok>
  map
</b> ifelse"#, &mut s);
    let v: Vec<_> = s.into_iter().collect();
    assert_eq!(v, ["home", "icon", "left_panel_open", "map", "play_arrow", "stop"]);
}
