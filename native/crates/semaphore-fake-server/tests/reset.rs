//! The `reset` control: a shared server goes back to its scenario between tests (#1312).

mod common;

use common::*;
use semaphore_fake_server::entity_uuid;
use serde_json::{Value, json};

async fn members(client: &reqwest::Client, base: &str, community: &str) -> Vec<String> {
    let token = login(client, base).await["accessToken"]
        .as_str()
        .expect("a token")
        .to_owned();
    let body: Value = client
        .get(format!("{base}/api/membership/community/{community}"))
        .bearer_auth(token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let mut ids: Vec<String> = body["members"]
        .as_array()
        .unwrap_or_else(|| panic!("a member list: {body}"))
        .iter()
        .map(|member| member["userId"].as_str().unwrap().to_owned())
        .collect();
    ids.sort();
    ids
}

#[tokio::test]
async fn reset_brings_back_a_kicked_member() {
    let server = start("showcase").await;
    let (client, base) = (http(), server.base_url());
    let community = entity_uuid("c-couch");
    let zara = entity_uuid("u-zara");
    let before = members(&client, &base, &community).await;
    assert!(
        before.contains(&zara),
        "zara starts as a member: {before:?}"
    );

    let kick = json!({
        "moderatorId": entity_uuid("me"), "action": "kick",
        "communityId": community, "userId": zara,
    });
    let (status, answer) = post(&client, &base, "/__control/moderate_as", kick).await;
    assert_eq!(status, 200, "{answer}");
    assert!(!members(&client, &base, &community).await.contains(&zara));

    let (status, answer) = post(&client, &base, "/__control/reset", json!({})).await;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(members(&client, &base, &community).await, before);
}
