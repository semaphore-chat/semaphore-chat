//! A second server (`ScenarioSource::Second`): the same ids, other words and pictures.

mod common;

use common::*;
use semaphore_fake_server::{FakeServer, ScenarioSource, message_uuid};

#[tokio::test]
async fn a_second_server_has_the_same_ids_and_shows_other_words_and_pictures() {
    let first = start("showcase").await;
    let second = FakeServer::start(ScenarioSource::Second(Box::new(ScenarioSource::Named(
        "showcase",
    ))))
    .await
    .expect("the scenario loads");

    let id = message_uuid("sc-cc-pit-caption");
    let (a, b) = (
        first.message(&id).expect("on the first"),
        second
            .message(&id)
            .expect("on the second, under the same id"),
    );
    assert_eq!((&a.channel_id, &a.author_id), (&b.channel_id, &b.author_id));
    let text = |message| {
        serde_json::to_value(message).expect("json")["spans"]
            .to_string()
            .contains("[second] ")
    };
    assert!(!text(a));
    assert!(text(b));

    let client = http();
    let mut pictures = Vec::new();
    for server in [&first, &second] {
        let url = format!("{}/api/file/sc-avatar-me", server.base_url());
        let response = client.get(url).header("Authorization", TOKEN).send().await;
        let response = response.expect("the fake answers");
        assert_eq!(response.status().as_u16(), 200);
        pictures.push(response.bytes().await.expect("a body"));
    }
    assert_ne!(pictures[0], pictures[1]);
}
