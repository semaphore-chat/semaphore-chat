//! Where direct messages are read, by file. A message's text is read only through
//! `State::content_of`, which gives the opened text of an encrypted one and never the server's
//! stand-in.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// The uses of `.spans` per file. A new one is looked at before its count goes up here.
const SPANS: &[(&str, usize)] = &[
    ("semaphore-core/commands/actions.rs", 6),
    ("semaphore-core/commands/dms.rs", 8),
    ("semaphore-core/commands/notify.rs", 4),
    ("semaphore-core/e2ee/chat/opened.rs", 6),
    ("semaphore-core/send.rs", 1),
    ("semaphore-core/store.rs", 6),
    ("semaphore-core/uploads.rs", 1),
];

/// The uses of `word` in each source file under `root`, tests aside.
fn count(root: &Path, name: &str, word: &str, found: &mut BTreeMap<String, usize>) {
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        let file = path.file_name().unwrap().to_str().unwrap().to_owned();
        let named = format!("{name}/{file}");
        if path.is_dir() {
            count(&path, &named, word, found);
        } else if file.ends_with(".rs") && !file.ends_with("tests.rs") {
            let source = fs::read_to_string(&path).unwrap();
            let uses = source
                .match_indices(word)
                .filter(|(at, _)| {
                    let after = source[at + word.len()..].chars().next();
                    !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
                })
                .count();
            if uses > 0 {
                found.insert(named, uses);
            }
        }
    }
}

#[test]
fn a_messages_text_is_read_where_it_was_looked_at() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut found = BTreeMap::new();
    for name in ["semaphore-core", "semaphore-ffi"] {
        count(&crates.join(name).join("src"), name, ".spans", &mut found);
    }
    let listed: BTreeMap<String, usize> = SPANS
        .iter()
        .map(|(file, uses)| ((*file).to_owned(), *uses))
        .collect();
    assert_eq!(
        found, listed,
        "text is read through State::content_of (e2ee/chat/opened.rs)"
    );
}
