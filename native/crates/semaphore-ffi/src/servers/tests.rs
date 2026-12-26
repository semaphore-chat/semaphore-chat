use super::*;
use semaphore_core::model::{Conversation, MessageLink};
use semaphore_core::model::{DmRow, NotificationKind, NotificationRow};

fn id() -> ServerId {
    ServerId::try_from("0000000000000001".to_owned()).unwrap()
}

fn status() -> ServerStatus {
    ServerStatus {
        id: id(),
        name: "s1".to_owned(),
        state: ServerState::Online,
        notifications: true,
    }
}

#[test]
fn a_merged_row_carries_the_key_of_that_servers_inbox_lines() {
    let mention = NotificationRow {
        id: "m".to_owned(),
        kind: NotificationKind::Mention,
        author: Default::default(),
        link: MessageLink {
            conversation: Conversation::Channel { id: "c".to_owned() },
            message_id: None,
            community_id: None,
        },
        parent_message_id: None,
        channel_name: None,
        preview: String::new(),
        created_at_ms: 5,
        read: false,
    };
    let dm = DmRow {
        id: "a".to_owned(),
        ..DmRow::default()
    };
    let lines = crate::inbox::inbox_lines(vec![dm.clone()], vec![mention.clone()], None);
    let merged = merge_inbox(
        InboxTab::All,
        vec![ServerInbox {
            server: status(),
            dms: DmList {
                state: LoadState::Ready,
                rows: vec![dm],
            },
            notifications: NotificationList {
                state: LoadState::Ready,
                rows: vec![mention],
                unread_count: 0,
                has_more: true,
            },
            page_failed: false,
        }],
        None,
    );
    let row_keys: Vec<_> = merged.rows.iter().map(|r| r.row_key.clone()).collect();
    assert_eq!(row_keys, lines.order);
    assert_eq!(row_keys, ["mention:m", "dm:a"]);
    assert_eq!(merged.rows[0].key, "0000000000000001/mention:m");
    assert_eq!((merged.load_more, merged.shown_to), (vec![id()], Some(0)));
}

#[test]
fn a_dock_pin_goes_in_as_that_servers_community() {
    let communities: Vec<CommunityRow> = ["x", "y"]
        .iter()
        .map(|id| CommunityRow {
            id: (*id).to_owned(),
            name: (*id).to_owned(),
            avatar_file_id: None,
            unread_count: 0,
            mention_count: 0,
        })
        .collect();
    let pins = default_pins(id(), communities.clone());
    let servers = vec![ServerCommunities {
        server: status(),
        username: None,
        communities,
    }];
    let dock = dock_model(pins, servers, 1);
    assert_eq!(dock.pins.len(), 1);
    assert_eq!(
        (&dock.pins[0].server, dock.pins[0].community.id.as_str()),
        (&id(), "x")
    );
}
