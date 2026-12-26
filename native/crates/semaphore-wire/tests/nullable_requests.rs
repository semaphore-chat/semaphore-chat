//! Nullable, optional request fields are `Option<Option<T>>`: left out, `null`, or a value.

use semaphore_wire::types::{
    CreateCommunityDto, ReplaceOverwriteInputDto, UpdateAppearanceSettingsDto, UpdateCommunityDto,
};
use serde_json::{Value, json};

fn sent(body: &impl serde::Serialize) -> Value {
    serde_json::to_value(body).unwrap()
}

#[test]
fn a_field_left_alone_is_not_sent() {
    assert_eq!(sent(&UpdateAppearanceSettingsDto::default()), json!({}));
    assert_eq!(sent(&UpdateCommunityDto::default()), json!({}));
}

#[test]
fn null_and_a_value_are_told_apart() {
    let body = UpdateAppearanceSettingsDto {
        dark_theme: Some(None),
        light_theme: Some(Some("taxi".parse().unwrap())),
        custom_dark: Some(None),
        ..Default::default()
    };
    assert_eq!(
        sent(&body),
        json!({ "darkTheme": null, "lightTheme": "taxi", "customDark": null })
    );
}

#[test]
fn a_set_field_sends_what_it_did_before() {
    let community = CreateCommunityDto {
        avatar: None,
        banner: None,
        description: Some(Some("Frogs".parse().unwrap())),
        name: "Pond".parse().unwrap(),
    };
    assert_eq!(
        sent(&community),
        json!({ "name": "Pond", "description": "Frogs" })
    );
}

/// Reading is as it was: a `null` in a body read and sent again is left out, not sent.
#[test]
fn reading_is_unchanged() {
    let row: ReplaceOverwriteInputDto = serde_json::from_value(json!({
        "targetType": "EVERYONE", "allow": [], "deny": [], "roleId": null,
    }))
    .unwrap();
    assert_eq!(row.role_id, None);
    assert!(sent(&row).get("roleId").is_none());
}
