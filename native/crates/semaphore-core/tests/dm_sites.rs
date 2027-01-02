//! Where direct messages are read and written, by file.
//!
//! A message's text is read only through `State::content_of`, which gives the opened text of an
//! encrypted one and never the server's stand-in.
//!
//! What goes into a DM leaves through `src/dm_post.rs`, or asks `Core::guard_dm` first. The
//! names that can write one are listed per file below.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// The uses of `.spans` per file. A new one is looked at before its count goes up here.
const SPANS: &[(&str, usize)] = &[
    ("semaphore-core/commands/actions.rs", 6),
    ("semaphore-core/commands/dms.rs", 8),
    ("semaphore-core/commands/notify.rs", 4),
    ("semaphore-core/e2ee/chat/opened.rs", 6),
    // One of them is what was written, put into its payload.
    ("semaphore-core/send.rs", 2),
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

/// Every name that can write into a DM, with its uses per file. `dm_post.rs` holds the writes of
/// messages and edits; the rest are the declarations, and the ways that ask `guard_dm` or take
/// something back.
const WAYS_OUT: &[(&str, &[(&str, usize)])] = &[
    // The leaves made without the rules, each for what is no DM of two.
    ("Leave::channel", &[("semaphore-core/e2ee/chat/way.rs", 2)]),
    ("Leave::group", &[("semaphore-core/e2ee/chat/way.rs", 1)]),
    // A file's bytes, readable: asked about before it, but for a clip of one's own library.
    (
        "file_upload_controller_upload_file",
        &[
            ("semaphore-core/backend/files.rs", 1),
            ("semaphore-core/backend/mod.rs", 1),
            ("semaphore-core/commands/clip_upload.rs", 1),
            ("semaphore-core/commands/community_admin.rs", 1),
            ("semaphore-core/commands/profile.rs", 1),
            ("semaphore-core/uploads.rs", 1),
            ("semaphore-net/backend/files.rs", 1),
        ],
    ),
    (
        "emit_with_ack",
        &[
            ("semaphore-net/realtime.rs", 2),
            ("semaphore-net/socket.rs", 7),
            ("semaphore-core/dm_post.rs", 1),
            ("semaphore-core/realtime.rs", 1),
            ("semaphore-ffi/media.rs", 1),
        ],
    ),
    ("SEND_DIRECT_MESSAGE", &[("semaphore-core/send.rs", 2)]),
    ("SEND_THREAD_REPLY", &[("semaphore-core/send.rs", 2)]),
    (
        "messages_controller_update",
        &[
            ("semaphore-net/backend/e2ee.rs", 1),
            ("semaphore-net/backend/messages.rs", 2),
            ("semaphore-core/backend/messages.rs", 1),
            ("semaphore-core/dm_post.rs", 1),
        ],
    ),
    ("messages_controller_create", &[]),
    (
        "add_attachment",
        &[
            ("semaphore-net/backend/files.rs", 2),
            ("semaphore-core/backend/files.rs", 1),
            ("semaphore-core/uploads.rs", 2),
        ],
    ),
    (
        "add_reaction",
        &[
            ("semaphore-net/backend/messages.rs", 2),
            ("semaphore-app/conversation/actions.rs", 1),
            ("semaphore-core/backend/messages.rs", 1),
            ("semaphore-core/commands/actions.rs", 2),
            ("semaphore-core/commands/messages.rs", 2),
            ("semaphore-ffi/actions.rs", 2),
            ("semaphore-ffi/media.rs", 1),
        ],
    ),
    (
        "share_clip",
        &[
            ("semaphore-net/backend/replay.rs", 2),
            ("semaphore-app/root/replay.rs", 1),
            ("semaphore-core/backend/replay.rs", 1),
            ("semaphore-core/commands/replay.rs", 2),
            ("semaphore-core/model/replay.rs", 1),
            ("semaphore-ffi/voice_w4.rs", 2),
        ],
    ),
    (
        "capture_replay",
        &[
            ("semaphore-net/backend/replay.rs", 2),
            ("semaphore-app/root/replay.rs", 1),
            ("semaphore-core/backend/replay.rs", 1),
            ("semaphore-core/commands/replay.rs", 4),
            ("semaphore-ffi/voice_w4.rs", 2),
        ],
    ),
    (
        "register_clip",
        &[
            ("semaphore-net/backend/replay.rs", 2),
            ("semaphore-core/backend/replay.rs", 1),
            ("semaphore-core/commands/clip_upload.rs", 1),
        ],
    ),
    (
        "e2ee_post_message",
        &[
            ("semaphore-net/backend/e2ee.rs", 1),
            ("semaphore-core/backend/e2ee.rs", 1),
        ],
    ),
    (
        "e2ee_edit_message",
        &[
            ("semaphore-net/backend/e2ee.rs", 1),
            ("semaphore-core/backend/e2ee.rs", 1),
        ],
    ),
];

#[test]
fn a_write_to_a_dm_goes_through_the_one_way_out() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for (word, sites) in WAYS_OUT {
        let mut found = BTreeMap::new();
        for name in [
            "semaphore-core",
            "semaphore-ffi",
            "semaphore-app",
            "semaphore-net",
        ] {
            count(&crates.join(name).join("src"), name, word, &mut found);
        }
        let listed: BTreeMap<String, usize> = sites
            .iter()
            .map(|(file, uses)| ((*file).to_owned(), *uses))
            .collect();
        assert_eq!(
            found, listed,
            "{word}: writes to a DM go through dm_post.rs"
        );
    }
}
