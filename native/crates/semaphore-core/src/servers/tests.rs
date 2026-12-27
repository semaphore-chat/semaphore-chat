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
fn changes_made_at_once_all_survive() {
    let dir = Dir::new();
    dir.last_server(A);
    dir.start();
    let server = only(&dir.list()).id.clone();
    let together = std::sync::Barrier::new(16);
    std::thread::scope(|scope| {
        for n in 0..16 {
            let (dir, server, together) = (&dir, server.clone(), &together);
            scope.spawn(move || {
                together.wait();
                update(&dir.0, |list, _| {
                    list.pins.push(Pin {
                        server,
                        community_id: format!("c{n:02}"),
                        extra: Map::new(),
                    });
                    true
                });
            });
        }
    });
    let mut pinned: Vec<String> = dir
        .list()
        .pins
        .into_iter()
        .map(|p| p.community_id)
        .collect();
    pinned.sort();
    let all: Vec<String> = (0..16).map(|n| format!("c{n:02}")).collect();
    assert_eq!(pinned, all);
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
    assert!(only(&list).legacy, "its files name no server either");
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

/// What a later build may leave: three servers, two of them accounts on one address, with pins and
/// fields this build doesn't know.
const THREE: &str = r#"{"version":1,"later":1,"last":"000000000000000a",
    "servers":[
      {"id":"000000000000000a","url":"https://chat.example.com","legacy":false,
       "account":{"user_id":"alice","username":"alice","home":"x"},"notifications":false},
      {"id":"000000000000000b","url":"https://chat.example.com","legacy":false,"name":"Work",
       "account":{"user_id":"bob","username":"bob"},"notifications":false},
      {"id":"000000000000000c","url":"http://10.0.0.2:3000","legacy":false,
       "account":{"user_id":"carol","username":"carol"}}],
    "pins":[{"server":"000000000000000a","community_id":"a"},
            {"server":"000000000000000b","community_id":"b","order":2},
            {"server":"000000000000000c","community_id":"c"}]}"#;

/// The entry and pins of each of `ids`, as the file holds them.
fn held(dir: &Dir, ids: &[&str]) -> Vec<Value> {
    let value: Value = serde_json::from_str(&dir.text()).unwrap();
    let of = |list: &str, key: &str| -> Vec<Value> {
        let all = value[list].as_array().unwrap().iter();
        all.filter(|item| ids.iter().any(|id| item[key] == *id))
            .cloned()
            .collect()
    };
    [of("servers", "id"), of("pins", "server")].concat()
}

#[test]
fn servers_this_build_is_not_using_are_left_alone() {
    let (a, b, c) = ("000000000000000a", "000000000000000b", "000000000000000c");
    let dir = Dir::new();
    dir.write(THREE);
    dir.last_server(A);
    let others = held(&dir, &[b, c]);
    assert_eq!(others.len(), 4);

    // A restore: the start, then the session.
    dir.start();
    sign_in(&dir, A, "alice");
    assert_eq!(held(&dir, &[b, c]), others);
    let list = dir.list();
    assert_eq!(list.last.as_ref().unwrap().as_str(), a);
    assert!(!list.servers[0].legacy, "using it doesn't make it one");
    assert_eq!(list.servers[0].account.as_ref().unwrap().extra["home"], "x");

    record_sign_out(&dir.0, A);
    assert_eq!(held(&dir, &[b, c]), others);
    assert_eq!(dir.list().servers[0].account, None);

    // A change to a server the list doesn't have takes the place of the one in use, only.
    let new = "https://new.example.com";
    sign_in(&dir, new, "dan");
    assert_eq!(held(&dir, &[b, c]), others);
    let list = dir.list();
    assert_eq!(list.servers.len(), 3, "{list:?}");
    assert_eq!(list.pins.len(), 2);
    let added = list.entry(new).unwrap();
    assert!(added.legacy);
    assert_eq!(list.last.as_ref(), Some(&added.id));
    assert_eq!(dir.list().extra["later"], 1);

    // And to one it has: that one is used, and the one left stays.
    let added = added.id.to_string();
    record_sign_out(&dir.0, new);
    let kept = held(&dir, &[b, &added]);
    sign_in(&dir, B, "carol");
    assert_eq!(held(&dir, &[b, &added]), kept);
    assert_eq!(dir.list().last.unwrap().as_str(), c);
}

#[test]
fn two_accounts_on_one_address_both_survive() {
    let (a, b) = ("000000000000000a", "000000000000000b");
    let dir = Dir::new();
    dir.write(THREE);
    dir.last_server(A);
    // `last` holds alice: bob's session goes to bob's entry.
    let alice = held(&dir, &[a]);
    sign_in(&dir, A, "bob");
    assert_eq!(held(&dir, &[a]), alice);
    assert_eq!(dir.list().last.unwrap().as_str(), b);
    // A third account is added beside them.
    let both = held(&dir, &[a, b]);
    sign_in(&dir, A, "erin");
    assert_eq!(held(&dir, &[a, b]), both);
    assert_eq!(dir.list().servers.len(), 4);
}

#[test]
fn several_accounts_and_none_in_use_wait_for_the_session() {
    let dir = Dir::new();
    dir.write(&THREE.replace(
        r#""last":"000000000000000a""#,
        r#""last":"000000000000000c""#,
    ));
    dir.last_server(A);
    let text = dir.text();
    dir.start();
    assert_eq!(dir.text(), text);
    sign_in(&dir, A, "bob");
    assert_eq!(dir.list().last.unwrap().as_str(), "000000000000000b");
    assert_eq!(dir.list().servers.len(), 3);
}

#[test]
fn of_several_legacy_entries_one_owns_the_old_files() {
    let entry = |id: &str, url: &str, legacy: bool| {
        format!(r#"{{"id":"{id}","url":"{url}","legacy":{legacy}}}"#)
    };
    let list = |last: &str, entries: &[String]| -> ServerList {
        serde_json::from_str(&format!(
            r#"{{"version":1,"last":"{last}","servers":[{}]}}"#,
            entries.join(",")
        ))
        .unwrap()
    };
    let (one, two, three) = ("1111111111111111", "2222222222222222", "3333333333333333");
    let both = [entry(one, A, true), entry(two, B, true)];
    assert_eq!(list(two, &both).legacy_owner().unwrap().url, B);
    let newer = [entry(one, A, true), entry(three, B, false)];
    assert_eq!(list(three, &newer).legacy_owner().unwrap().url, A);
    assert!(
        list(three, &[entry(three, B, false)])
            .legacy_owner()
            .is_none()
    );
}

#[test]
fn the_old_files_belong_to_last_server_and_without_one_to_the_lists_owner() {
    let dir = Dir::new();
    assert_eq!(legacy_address(&dir.0), None);
    sign_in(&dir, A, "u1");
    assert_eq!(legacy_address(&dir.0).as_deref(), Some(A));
    std::fs::remove_file(dir.0.join(LAST_SERVER_FILE)).unwrap();
    assert_eq!(legacy_address(&dir.0).as_deref(), Some(A));
}

#[test]
fn a_known_server_keeps_its_id_and_names_the_legacy_one() {
    let dir = Dir::new();
    dir.last_server("https://a.example");
    let first = known_servers(&dir.0);
    assert_eq!(first.len(), 1);
    assert!(first[0].legacy);
    assert_eq!(known_servers(&dir.0), first);
    assert_eq!(
        known_server(&dir.0, "https://a.example/"),
        Some(first[0].clone())
    );

    // A server signed in to before `last-server` names it: added, and reading doesn't undo it.
    let next = known_server(&dir.0, "https://b.example").unwrap();
    assert_ne!(next.id, first[0].id);
    assert_eq!(known_servers(&dir.0), vec![next]);
}

#[test]
fn of_two_servers_only_one_is_the_legacy_one() {
    let dir = Dir::new();
    dir.write(
        r#"{"version":1,"last":"000000000000000b","servers":[
        {"id":"000000000000000a","url":"https://a.example","legacy":true},
        {"id":"000000000000000b","url":"https://b.example","legacy":false}]}"#,
    );
    let known = known_servers(&dir.0);
    assert_eq!(
        known.iter().map(|s| s.legacy).collect::<Vec<_>>(),
        [true, false]
    );
}

#[test]
fn using_a_second_server_never_makes_it_the_legacy_one() {
    let dir = Dir::new();
    dir.write(&format!(
        r#"{{"version":1,"last":"000000000000000a","servers":[
        {{"id":"000000000000000a","url":"{A}","legacy":true}},
        {{"id":"000000000000000b","url":"{B}","legacy":false}}]}}"#
    ));
    dir.last_server(A);
    let flags = |dir: &Dir| -> Vec<bool> { dir.list().servers.iter().map(|s| s.legacy).collect() };
    sign_in(&dir, B, "u");
    rename(&dir.0, B, Some("Work"));
    record_sign_out(&dir.0, B);
    dir.start();
    assert_eq!(flags(&dir), [true, false]);
    assert_eq!(dir.list().legacy_owner().unwrap().url, A);
    // A change from it to a server the list doesn't have: still not that one.
    sign_in(&dir, "https://new.example.com", "u");
    assert_eq!(flags(&dir), [true, false]);
    assert_eq!(dir.list().legacy_owner().unwrap().url, A);
}

#[test]
fn a_one_server_installs_change_of_server_or_account_stays_the_first_server() {
    let dir = Dir::new();
    dir.last_server(A);
    dir.start();
    sign_in(&dir, A, "u");
    record_sign_out(&dir.0, A);
    sign_in(&dir, B, "v");
    assert!(only(&dir.list()).legacy);
    // Another account on the address, with no sign-out recorded: it takes over.
    sign_in(&dir, B, "w");
    let list = dir.list();
    let owner = list.legacy_owner().unwrap();
    assert_eq!(owner.account.as_ref().unwrap().user_id, "w");
}

#[test]
fn ids_stay_the_same_while_the_list_cannot_be_saved() {
    let dir = Dir::new();
    dir.last_server(A);
    // A directory where the file should be: every write fails.
    std::fs::create_dir(dir.0.join(SERVERS_FILE)).unwrap();
    let first = known_servers(&dir.0);
    assert_eq!(known_servers(&dir.0), first);
    assert_eq!(known_server(&dir.0, A), Some(first[0].clone()));
    // Once it can be written, those ids are what is saved.
    std::fs::remove_dir(dir.0.join(SERVERS_FILE)).unwrap();
    dir.start();
    assert!(dir.text().contains(first[0].id.as_str()));
    assert_eq!(known_servers(&dir.0), first);

    // A newer build's file is never written, and its stand-in keeps its ids too.
    let newer = Dir::new();
    newer.last_server(A);
    newer.write(r#"{"version":2}"#);
    assert_eq!(known_servers(&newer.0), known_servers(&newer.0));
}

#[test]
fn an_entry_off_screen_signs_in_and_out_without_becoming_the_last() {
    let mut list = ServerList::default();
    list.signed_in("https://a.example", "u1", "amy", None);
    let a = list.last.clone().expect("a");
    // A second entry, as PR 3's "Add" will make one.
    let mut second = list.servers[0].clone();
    second.id = ServerId::random().expect("an id");
    second.url = "https://b.example".into();
    second.legacy = false;
    let b = second.id.clone();
    list.servers.push(second);
    list.last = Some(b.clone());
    let saved = vec![SavedCommunity {
        id: "c1".into(),
        name: "Moss".into(),
        extra: Default::default(),
    }];
    assert!(list.set_communities(&a, saved.clone()));
    assert!(!list.entry_signed_in(&a, "u1", "amy"), "nothing new");
    assert_eq!(list.servers[0].communities, saved);
    assert!(list.entry_signed_in(&a, "u3", "cam"));
    assert!(list.servers[0].communities.is_empty(), "another account's");
    list.set_communities(&a, saved);
    assert!(list.entry_signed_out(&a));
    assert!(list.servers[0].account.is_none() && list.servers[0].communities.is_empty());
    assert_eq!(list.last, Some(b));
}

fn id(raw: &str) -> ServerId {
    ServerId::try_from(format!("{raw:0>16}")).expect("an id")
}

fn pin(server: &str, community: &str) -> Pin {
    Pin {
        server: id(server),
        community_id: community.into(),
        extra: Default::default(),
    }
}

#[test]
fn an_added_server_sits_beside_the_first_and_owns_nothing_older() {
    let dir = Dir::new();
    dir.last_server(A);
    dir.start();
    add_server(&dir.0, &id("bb"), B, Some("Beta"));
    let list = dir.list();
    assert_eq!(list.servers.len(), 2);
    let added = list.entry(B).expect("added");
    assert_eq!(added.id, id("bb"));
    assert!(!added.legacy && added.notifications && !added.removing);
    assert_eq!(added.name.as_deref(), Some("Beta"));
    // Neither a known address, however spelled, nor a known id is taken twice.
    add_server(&dir.0, &id("cc"), "http://10.0.0.2:3000/", None);
    add_server(&dir.0, &id("bb"), "https://other.example", None);
    assert_eq!(dir.list().servers.len(), 2);
}

#[test]
fn removing_leaves_nothing_of_the_server_in_the_list() {
    let dir = Dir::new();
    add_server(&dir.0, &id("aa"), A, None);
    add_server(&dir.0, &id("bb"), B, Some("Beta"));
    record_pins(&dir.0, vec![pin("aa", "c-1"), pin("bb", "c-1")]);
    record_removing(&dir.0, &id("bb"));
    assert!(dir.list().entry(B).expect("still there").removing);
    record_removed(&dir.0, &id("bb"));
    let list = dir.list();
    assert_eq!(list.servers.len(), 1);
    assert_eq!(list.pins, [pin("aa", "c-1")]);
    let text = dir.text();
    assert!(!text.contains("bb") && !text.contains("10.0.0.2") && !text.contains("Beta"));
}

#[test]
fn the_notification_switch_and_the_name_are_per_server() {
    let dir = Dir::new();
    add_server(&dir.0, &id("aa"), A, None);
    add_server(&dir.0, &id("bb"), B, None);
    // On is what a file without the key means, and is not written.
    assert!(!dir.text().contains("notifications"));
    record_notifications(&dir.0, &id("bb"), false);
    rename_entry(&dir.0, &id("bb"), Some("Work"));
    let list = dir.list();
    assert!(list.entry(A).unwrap().notifications);
    assert!(!list.entry(B).unwrap().notifications);
    assert_eq!(list.entry(B).unwrap().name.as_deref(), Some("Work"));
    assert_eq!(list.entry(A).unwrap().name, None);
}

#[test]
fn one_address_is_the_same_however_it_is_spelled() {
    assert!(same_address(
        "chat.example.com",
        "https://chat.example.com/"
    ));
    assert!(!same_address(A, B));
    assert!(!same_address("http://chat.example.com", A));
    assert!(!same_address("", ""));
}

#[test]
fn an_entry_still_being_removed_gives_way_to_an_add_or_a_sign_in() {
    let entry = |list: &ServerList| list.entry("https://chat.example.com").cloned().unwrap();
    let dir = Dir::new();
    let old = ServerId::random().unwrap();
    add_server(&dir.0, &old, "https://chat.example.com", Some("Old"));
    record_removing(&dir.0, &old);
    let new = ServerId::random().unwrap();
    let replaced = add_server(&dir.0, &new, "https://chat.example.com", None);
    assert_eq!(replaced, std::slice::from_ref(&old));
    let list = ServerList::load(&dir.0, None);
    assert_eq!(list.servers.len(), 1);
    assert_eq!(entry(&list).id, new);
    assert!(!entry(&list).removing);

    record_removing(&dir.0, &new);
    let mut list = ServerList::load(&dir.0, None);
    assert!(list.signed_in("https://chat.example.com", "u", "me", None));
    assert!(!entry(&list).removing, "a server in use is not removed");
}
