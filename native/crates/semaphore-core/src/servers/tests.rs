use super::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

const A: &str = "https://chat.example.com";
const B: &str = "http://10.0.0.2:3000";

struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "semaphore-servers-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn last_server(&self, url: &str) {
        std::fs::write(self.0.join(LAST_SERVER_FILE), format!("{url}\n")).unwrap();
    }

    fn write(&self, text: &str) {
        std::fs::write(self.0.join(SERVERS_FILE), text).unwrap();
    }

    fn text(&self) -> String {
        std::fs::read_to_string(self.0.join(SERVERS_FILE)).unwrap()
    }

    fn list(&self) -> ServerList {
        ServerList::load(&self.0, read_last_server(&self.0).as_deref())
    }

    fn start(&self) {
        start(&self.0, |_| None);
    }

    fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn only(list: &ServerList) -> &ServerEntry {
    assert_eq!(list.servers.len(), 1, "{list:?}");
    assert_eq!(list.last.as_ref(), Some(&list.servers[0].id));
    &list.servers[0]
}

/// What a sign-in does: the list first, then `last-server`, as the apps order them.
fn sign_in(dir: &Dir, url: &str, user: &str) {
    update(&dir.0, |list, _| {
        list.signed_in(url, user, &format!("{user}-name"), None)
    });
    dir.last_server(url);
}

#[test]
fn an_empty_data_folder_gets_no_list() {
    let dir = Dir::new();
    dir.start();
    assert_eq!(dir.files(), Vec::<String>::new());
    assert!(dir.list().servers.is_empty());
}

#[test]
fn the_first_start_makes_one_legacy_entry_from_last_server() {
    let dir = Dir::new();
    dir.last_server(A);
    start(&dir.0, |url| (url == A).then(|| "Home".to_owned()));
    let list = dir.list();
    let entry = only(&list);
    assert_eq!(
        (entry.url.as_str(), entry.name.as_deref(), entry.legacy),
        (A, Some("Home"), true)
    );
    assert_eq!(entry.account, None);
    assert_eq!(
        read_last_server(&dir.0).as_deref(),
        Some(A),
        "left as it was"
    );
    // The next start writes nothing and keeps the id.
    let text = dir.text();
    dir.start();
    assert_eq!(dir.text(), text);
}

#[test]
fn a_saved_list_reads_back_and_keeps_fields_it_does_not_know() {
    let dir = Dir::new();
    dir.write(
        r#"{"version":1,"later":{"a":1},"last":"00000000000000ab",
            "servers":[{"id":"00000000000000ab","url":"https://chat.example.com",
              "notifications":false,"account":{"user_id":"u","username":"n","home":"x"}}],
            "pins":[{"server":"00000000000000ab","community_id":"c","order":2}]}"#,
    );
    let mut list = dir.list();
    assert_eq!(only(&list).id.as_str(), "00000000000000ab");
    assert!(list.signed_in(A, "u", "renamed", None));
    list.save(&dir.0).unwrap();
    let value: Value = serde_json::from_str(&dir.text()).unwrap();
    assert_eq!(value["later"]["a"], 1);
    assert_eq!(value["servers"][0]["notifications"], false);
    assert_eq!(value["servers"][0]["account"]["home"], "x");
    assert_eq!(value["servers"][0]["account"]["username"], "renamed");
    assert_eq!(value["pins"][0]["order"], 2);
    assert_eq!(dir.list(), list);
}

#[test]
fn a_newer_versions_file_is_left_alone() {
    let dir = Dir::new();
    dir.last_server(A);
    let newer = r#"{"version":2,"servers":"another shape"}"#;
    dir.write(newer);
    dir.start();
    sign_in(&dir, B, "u");
    assert_eq!(dir.text(), newer);
    let list = dir.list();
    assert_eq!(only(&list).url, B, "in memory: what last-server says");
    assert!(list.save(&dir.0).is_err());
    assert_eq!(dir.files(), [LAST_SERVER_FILE, SERVERS_FILE]);
}

#[test]
fn a_file_that_does_not_read_is_set_aside_and_rebuilt() {
    for broken in [
        "",
        "{\"version\":1,\"servers\":[",
        "[1]",
        r#"{"servers":[]}"#,
        r#"{"version":1,"servers":[{"id":"nope","url":"https://chat.example.com"}]}"#,
    ] {
        let dir = Dir::new();
        dir.last_server(A);
        dir.write(broken);
        dir.start();
        let aside = dir.0.join("servers.json.corrupt");
        assert_eq!(std::fs::read_to_string(aside).unwrap(), broken);
        let list = dir.list();
        assert!(only(&list).legacy, "{broken}");
        assert_eq!(only(&list).url, A);
    }
}

#[test]
fn what_cannot_be_read_or_written_fails_nothing() {
    // A directory where the file should be: reading it fails, and it stays.
    let dir = Dir::new();
    dir.last_server(A);
    std::fs::create_dir(dir.0.join(SERVERS_FILE)).unwrap();
    dir.start();
    sign_in(&dir, A, "u");
    assert!(dir.0.join(SERVERS_FILE).is_dir());
    assert_eq!(only(&dir.list()).url, A);
    // No directory can be made at all.
    let file = dir.0.join(LAST_SERVER_FILE);
    let under_a_file = file.join("data");
    start(&under_a_file, |_| None);
    rename(&under_a_file, A, Some("x"));
    assert!(ServerList::default().save(&under_a_file).is_err());
}

#[cfg(unix)]
#[test]
fn a_read_only_folder_fails_nothing() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = Dir::new();
    dir.last_server(A);
    dir.write("broken");
    std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o500)).unwrap();
    dir.start();
    let list = dir.list();
    std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(only(&list).url, A);
}

#[cfg(unix)]
#[test]
fn the_file_is_its_owners_only_and_holds_no_secret() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = Dir::new();
    sign_in(&dir, A, "u");
    let mode = std::fs::metadata(dir.0.join(SERVERS_FILE))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    let value: Value = serde_json::from_str(&dir.text()).unwrap();
    // Sorted: a workspace build keeps the file's order, the crate alone doesn't.
    let keys = |value: &Value| {
        let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    };
    assert_eq!(keys(&value), ["last", "servers", "version"]);
    assert_eq!(
        keys(&value["servers"][0]),
        ["account", "id", "legacy", "url"]
    );
    assert_eq!(
        keys(&value["servers"][0]["account"]),
        ["user_id", "username"]
    );
}

#[test]
fn two_starts_at_once_leave_one_whole_entry() {
    let dir = Dir::new();
    dir.last_server(A);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| dir.start());
        }
    });
    assert_eq!(only(&dir.list()).url, A);
    assert_eq!(dir.files(), [LAST_SERVER_FILE, SERVERS_FILE]);
}

#[test]
fn sign_in_and_out_change_the_account_and_keep_the_entry() {
    let dir = Dir::new();
    dir.last_server(A);
    dir.start();
    let id = only(&dir.list()).id.clone();
    sign_in(&dir, A, "u");
    let mut list = dir.list();
    assert_eq!(only(&list).id, id);
    assert!(only(&list).legacy, "still the server from before the list");
    assert_eq!(only(&list).account.as_ref().unwrap().username, "u-name");
    assert!(!list.signed_out(B), "another address changes nothing");
    assert!(list.signed_out(A));
    assert_eq!(only(&list).account, None);
    assert!(!list.signed_out(A), "nothing more to change");
}

#[test]
fn a_sign_in_on_another_server_replaces_the_entry_and_its_pins() {
    let dir = Dir::new();
    sign_in(&dir, A, "u");
    let mut list = dir.list();
    let first = only(&list).id.clone();
    list.pins.push(Pin {
        server: first.clone(),
        community_id: "c".into(),
        extra: Map::new(),
    });
    list.save(&dir.0).unwrap();
    sign_in(&dir, B, "v");
    let list = dir.list();
    assert_eq!(only(&list).url, B);
    assert_ne!(only(&list).id, first);
    assert!(!only(&list).legacy);
    assert!(list.pins.is_empty());
}

#[test]
fn back_to_a_build_without_the_list_and_forward_again() {
    let dir = Dir::new();
    dir.last_server(A);
    dir.start();
    sign_in(&dir, A, "u");
    let first = dir.list();
    // The older build stays on A: nothing changes.
    dir.start();
    assert_eq!(dir.list(), first);
    // It changes server: only last-server says so.
    dir.last_server(B);
    dir.start();
    let list = dir.list();
    assert_eq!(only(&list).url, B);
    assert!(only(&list).legacy);
    assert_eq!(only(&list).account, None);
}

#[test]
fn a_typed_name_is_kept_until_it_is_changed() {
    let dir = Dir::new();
    sign_in(&dir, A, "u");
    rename(&dir.0, A, Some("Home"));
    sign_in(&dir, A, "u");
    assert_eq!(only(&dir.list()).name.as_deref(), Some("Home"));
    rename(&dir.0, A, None);
    assert_eq!(only(&dir.list()).name, None);
}

#[test]
fn an_address_is_stored_in_its_canonical_form() {
    let mut list = ServerList::default();
    assert!(list.signed_in("HTTPS://Chat.Example.com/", "u", "n", None));
    assert_eq!(only(&list).url, A);
    assert!(list.entry(A).is_some());
    assert!(!list.signed_in("https://user:password@chat.example.com", "u", "n", None));
}

#[test]
fn tags_round_trip_with_their_server() {
    let id = ServerId::random().unwrap();
    assert_eq!(id.as_str().len(), 16);
    assert_ne!(ServerId::random().unwrap(), id);
    for tag in ["dm:1", "a/b/c", ":/", "", "0123456789abcdef/x"] {
        let scoped = scoped_tag(&id, tag);
        assert_eq!(split_tag(&scoped), Some((id.clone(), tag)));
    }
    for tag in ["dm:1", "dm:a/b", "0123456789ABCDEF/x", "0123/x"] {
        assert_eq!(split_tag(tag), None, "{tag}");
    }
}
