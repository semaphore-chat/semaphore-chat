//! The spelling dictionary: read from the server, changes shown at once and taken back alone when
//! refused, and kept on the device by a server older than it.

mod common;

use common::w3::dictionary_json;
use common::*;
use semaphore_core::backend::BackendError;
use semaphore_core::model::{LoadState, ViewKey};
use semaphore_wire::enums::ErrorCode;

fn error(status: u16) -> BackendError {
    BackendError {
        status,
        code: ErrorCode::Unknown("TEST".into()),
        message: "refused".into(),
        retryable: false,
        retry_after_ms: None,
    }
}

#[tokio::test]
async fn the_dictionary_is_read_once_and_changes_show_at_once() {
    let rig = Rig::new().signed_in().await;
    rig.backend
        .w3
        .answer("dictionary", dictionary_json(&["dropbear"]));
    assert_eq!(rig.core.dictionary().state, LoadState::Loading);
    rig.core.run_until_idle().await;
    let view = rig.core.dictionary();
    assert_eq!(view.state, LoadState::Ready);
    assert_eq!(view.words, vec!["dropbear"]);
    assert!(view.synced);
    assert_eq!(view.limit, 5000);
    let events = format!("{:?}", rig.events.take());
    assert!(
        events.contains(&format!("{:?}", ViewKey::Dictionary)),
        "{events}"
    );

    let hold = rig.backend.w3.hold("dictionary_add");
    rig.backend.w3.answer(
        "dictionary_add",
        dictionary_json(&["dropbear", "tomatillo"]),
    );
    let add = rig.core.add_dictionary_word(" tomatillo ");
    let (result, ()) = tokio::join!(add, async {
        tokio::task::yield_now().await;
        let view = rig.core.dictionary();
        assert_eq!(view.words, vec!["dropbear", "tomatillo"]);
        assert!(view.saving);
        hold.send(()).unwrap();
    });
    result.unwrap();
    assert_eq!(
        rig.backend.w3.calls().last().unwrap(),
        "dictionary_add tomatillo"
    );
    let view = rig.core.dictionary();
    assert_eq!(view.words, vec!["dropbear", "tomatillo"]);
    assert!(!view.saving && !view.save_failed);
    assert_eq!(rig.backend.w3.count("dictionary"), 1);
}

#[tokio::test]
async fn a_refused_change_goes_back() {
    let rig = Rig::new().signed_in().await;
    rig.backend
        .w3
        .answer("dictionary", dictionary_json(&["dropbear"]));
    rig.core.dictionary();
    rig.core.run_until_idle().await;
    rig.backend.w3.fail_next("dictionary_remove", error(500));
    assert!(rig.core.remove_dictionary_word("dropbear").await.is_err());
    let view = rig.core.dictionary();
    assert_eq!(view.words, vec!["dropbear"]);
    assert!(view.save_failed);
}

#[tokio::test]
async fn a_word_the_server_would_refuse_is_not_sent() {
    let rig = Rig::new().signed_in().await;
    assert!(rig.core.add_dictionary_word("two words").await.is_err());
    assert!(rig.core.add_dictionary_word("").await.is_err());
    // URL parsing would resolve these away, onto another route.
    assert!(rig.core.add_dictionary_word(".").await.is_err());
    assert!(rig.core.add_dictionary_word("..").await.is_err());
    assert_eq!(rig.backend.w3.count("dictionary_add"), 0);
}

#[tokio::test]
async fn an_older_server_keeps_the_words_on_the_device() {
    let rig = Rig::new().signed_in().await;
    // No answer scripted: the fake says 404, as a server without the dictionary does.
    rig.core.dictionary();
    rig.core.run_until_idle().await;
    let view = rig.core.dictionary();
    assert_eq!(view.state, LoadState::Ready);
    assert!(!view.synced);
    assert!(view.words.is_empty());

    rig.core
        .set_device_dictionary(vec!["aiko".into(), "bad word".into()]);
    rig.core.add_dictionary_word("gracie").await.unwrap();
    rig.core.remove_dictionary_word("aiko").await.unwrap();
    assert_eq!(rig.core.dictionary().words, vec!["gracie"]);
    assert_eq!(rig.backend.w3.count("dictionary_add"), 0);
    assert_eq!(rig.backend.w3.count("dictionary_remove"), 0);
}

#[tokio::test]
async fn a_change_that_finds_an_older_server_lands_on_the_device() {
    let rig = Rig::new().signed_in().await;
    rig.backend.w3.fail_next("dictionary_add", error(404));
    rig.core.add_dictionary_word("pri").await.unwrap();
    rig.core.run_until_idle().await;
    let view = rig.core.dictionary();
    assert!(!view.synced);
    assert_eq!(view.words, vec!["pri"]);
    assert!(!view.save_failed);
}

#[tokio::test]
async fn signing_out_forgets_the_device_words() {
    let rig = Rig::new().signed_in().await;
    rig.core.dictionary();
    rig.core.run_until_idle().await;
    rig.core.set_device_dictionary(vec!["aiko".into()]);
    rig.core.sign_out().await.unwrap();
    let rig = rig.signed_in().await;
    rig.core.dictionary();
    rig.core.run_until_idle().await;
    assert!(rig.core.dictionary().words.is_empty());
}

#[tokio::test]
async fn a_change_refused_with_404_by_a_server_with_the_dictionary_reads_it_again() {
    let rig = Rig::new().signed_in().await;
    rig.backend
        .w3
        .answer("dictionary", dictionary_json(&["dropbear"]));
    rig.core.dictionary();
    rig.core.run_until_idle().await;
    rig.backend.w3.fail_next("dictionary_add", error(404));
    assert!(rig.core.add_dictionary_word("pri").await.is_err());
    rig.core.run_until_idle().await;
    let view = rig.core.dictionary();
    // Still the server's: the GET answered, so this isn't an older server.
    assert!(view.synced);
    assert_eq!(view.words, vec!["dropbear"]);
    assert!(view.save_failed);
    assert_eq!(rig.backend.w3.count("dictionary"), 2);
    // And later changes still go to the server.
    rig.backend
        .w3
        .answer("dictionary_add", dictionary_json(&["dropbear", "gracie"]));
    rig.core.add_dictionary_word("gracie").await.unwrap();
    assert_eq!(rig.core.dictionary().words, vec!["dropbear", "gracie"]);
}

#[tokio::test]
async fn device_words_go_to_a_server_that_gained_the_dictionary_once() {
    let rig = Rig::new().signed_in().await;
    rig.backend
        .w3
        .answer("dictionary", dictionary_json(&["dropbear"]));
    rig.backend.w3.answer(
        "dictionary_add",
        dictionary_json(&["aiko", "dropbear", "gracie"]),
    );
    // The host hands back what it kept for this account while the server had no dictionary.
    rig.core
        .set_device_dictionary(vec!["aiko".into(), "dropbear".into(), "gracie".into()]);
    let view = rig.core.dictionary();
    assert!(view.device_words_left);
    rig.core.run_until_idle().await;
    let view = rig.core.dictionary();
    assert!(view.synced);
    assert!(!view.device_words_left, "the host may forget its copy now");
    assert_eq!(view.words, vec!["aiko", "dropbear", "gracie"]);
    // Only what the server lacked, each once.
    let adds: Vec<String> = rig
        .backend
        .w3
        .calls()
        .into_iter()
        .filter(|call| call.starts_with("dictionary_add"))
        .collect();
    assert_eq!(adds, vec!["dictionary_add aiko", "dictionary_add gracie"]);
    // Nothing is sent again on a later read.
    rig.core.set_device_dictionary(Vec::new());
    rig.core.run_until_idle().await;
    assert_eq!(rig.backend.w3.count("dictionary_add"), 2);
}

#[tokio::test]
async fn a_failed_upload_keeps_the_rest_for_the_next_read() {
    let rig = Rig::new().signed_in().await;
    rig.backend.w3.answer("dictionary", dictionary_json(&[]));
    rig.backend.w3.fail_next("dictionary_add", error(503));
    rig.core.set_device_dictionary(vec!["aiko".into()]);
    rig.core.dictionary();
    rig.core.run_until_idle().await;
    assert!(rig.core.dictionary().device_words_left);
}
