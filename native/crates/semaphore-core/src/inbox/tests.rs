use super::*;
use crate::model::DmPreview;

fn user(id: &str, name: &str) -> UserView {
    UserView {
        id: id.to_owned(),
        username: name.to_lowercase(),
        display_name: Some(name.to_owned()),
        avatar_file_id: None,
    }
}

fn dm(id: &str, is_group: bool, names: &[&str], last: Option<(&str, &str, i64)>) -> DmRow {
    DmRow {
        id: id.to_owned(),
        is_group,
        members: names
            .iter()
            .map(|name| user(&format!("u-{}", name.to_lowercase()), name))
            .collect(),
        last_message: last.map(|(author, text, at)| DmPreview {
            author_id: author.to_owned(),
            text: text.to_owned(),
            sent_at_ms: at,
        }),
        ..DmRow::default()
    }
}

fn notification(id: &str, kind: NotificationKind, preview: &str, at: i64) -> NotificationRow {
    NotificationRow {
        id: id.to_owned(),
        kind,
        author: user("u-ava", "Ava"),
        link: MessageLink {
            community_id: Some("c".to_owned()),
            conversation: Conversation::Channel {
                id: "ch".to_owned(),
            },
            message_id: Some("m".to_owned()),
        },
        parent_message_id: None,
        channel_name: Some("general".to_owned()),
        preview: preview.to_owned(),
        created_at_ms: at,
        read: false,
    }
}

#[test]
fn a_dm_is_named_by_itself_or_its_people() {
    let mut row = dm("a", true, &["Ava", "Ben", "Cy", "Dee", "Eve"], None);
    let name = dm_name(&row);
    assert_eq!(name.label(), "Ava, Ben + 3");
    assert_eq!(name.full, "Ava, Ben, Cy, Dee, Eve");
    assert_eq!(dm_title(&row), name.full);
    row.name = Some("Crew".to_owned());
    assert_eq!(dm_name(&row).label(), "Crew");
    row.name = Some("  ".to_owned());
    assert_eq!(dm_name(&row).extra, 3);
    assert_eq!(
        dm_name(&dm("b", true, &["A", "B", "C"], None)).label(),
        "A, B, C"
    );
    assert_eq!(dm_title(&dm("c", false, &["Ava"], None)), "Ava");
    assert_eq!(dm_title(&dm("d", false, &[], None)), "Unknown User");
    assert_eq!(dm_title(&dm("e", true, &[], None)), "Group Chat");
}

#[test]
fn a_name_is_the_display_name_else_the_username() {
    let mut ava = user("u", "Ava");
    assert_eq!(user_name(&ava), "Ava");
    ava.display_name = Some(" ".to_owned());
    assert_eq!(user_name(&ava), "ava");
}

#[test]
fn a_preview_is_one_line_and_names_its_author_in_a_group() {
    let group = |author: &str, text: &str| dm("g", true, &["Ava", "Ben"], Some((author, text, 1)));
    let preview = |row: &DmRow| dm_preview(row, Some("me"));
    assert_eq!(
        preview(&group("me", "on\nmy   way")).unwrap(),
        "You: on my way"
    );
    assert_eq!(preview(&group("u-ben", "sure")).unwrap(), "Ben: sure");
    assert_eq!(preview(&group("u-gone", "hello")).unwrap(), "hello");
    assert_eq!(preview(&group("u-ben", " \n ")).unwrap(), "Ben: Message");
    let one = dm("a", false, &["Ava"], Some(("me", "a\r\nb", 1)));
    assert_eq!(preview(&one).unwrap(), "a b");
    assert_eq!(preview(&dm("q", false, &["Ava"], None)), None);
}

#[test]
fn mention_lines_say_who_where_and_what() {
    let line = |row: &NotificationRow| {
        let item = mention_item(row).unwrap();
        (item.title, item.preview)
    };
    let strings = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    assert_eq!(
        line(&notification(
            "1",
            NotificationKind::Mention,
            "hi\nthere",
            1
        )),
        strings("Ava in #general", "hi there")
    );
    assert_eq!(
        line(&notification(
            "2",
            NotificationKind::MentionEveryone,
            "lunch?",
            1
        )),
        strings("Ava in #general", "Mentioned everyone: lunch?")
    );
    assert_eq!(
        line(&notification("3", NotificationKind::ThreadReply, "", 1)),
        strings("Ava replied in #general", "Replied in a thread")
    );
    let mut nowhere = notification("4", NotificationKind::MentionEveryone, "lunch?", 1);
    nowhere.channel_name = None;
    assert_eq!(line(&nowhere), strings("Ava mentioned everyone", "lunch?"));
    nowhere.author = UserView::default();
    nowhere.kind = NotificationKind::Mention;
    let item = mention_item(&nowhere).unwrap();
    assert_eq!(item.title, "Someone mentioned you");
    assert_eq!(item.author, None);
    assert!(item.is_mention);
}

#[test]
fn nothing_of_a_dm_but_a_thread_reply_and_no_call_is_a_mention() {
    for kind in [
        NotificationKind::DirectMessage,
        NotificationKind::IncomingCall,
    ] {
        assert_eq!(mention_item(&notification("1", kind, "x", 1)), None);
    }
    let in_dm = |kind| {
        let mut row = notification("1", kind, "", 1);
        row.link.conversation = Conversation::DirectMessage { id: "d".to_owned() };
        row.link.community_id = None;
        row.channel_name = None;
        row
    };
    for kind in [
        NotificationKind::Mention,
        NotificationKind::MentionEveryone,
        NotificationKind::ChannelMessage,
    ] {
        assert!(is_mention_notification(&notification("1", kind, "x", 1)));
        assert!(!is_mention_notification(&in_dm(kind)));
    }
    let reply = mention_item(&in_dm(NotificationKind::ThreadReply)).unwrap();
    assert_eq!(reply.title, "Ava replied in a thread");
    assert_eq!(reply.preview, "Replied in a thread");
    assert!(!reply.is_mention);
}

#[test]
fn rows_are_newest_first_and_all_merges_both() {
    let dms = [
        dm("a", false, &["Ava"], Some(("u-ava", "x", 30))),
        dm("b", false, &["Ben"], None),
        dm("c", false, &["Cy"], Some(("u-cy", "x", 10))),
    ];
    let mentions = [
        notification("m1", NotificationKind::Mention, "x", 30),
        notification("m2", NotificationKind::Mention, "x", 40),
        notification("d", NotificationKind::DirectMessage, "x", 50),
    ];
    let keys = |tab| {
        inbox_rows(tab, &dms, &mentions)
            .iter()
            .map(|row| row.key().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        keys(InboxTab::All),
        ["mention:m2", "dm:a", "mention:m1", "dm:c", "dm:b"]
    );
    assert_eq!(keys(InboxTab::Messages), ["dm:a", "dm:c", "dm:b"]);
    assert_eq!(keys(InboxTab::Mentions), ["mention:m2", "mention:m1"]);
}

#[test]
fn a_dm_thread_reply_that_mentions_this_user_is_on_the_mentions_tab() {
    let mut row = notification("n", NotificationKind::DirectMessage, "", 1);
    row.link.conversation = Conversation::DirectMessage {
        id: "dm".to_owned(),
    };
    row.channel_name = None;
    assert!(!is_mention_notification(&row), "a DM's own message isn't");
    row.parent_message_id = Some("parent".to_owned());
    let item = mention_item(&row).unwrap();
    assert_eq!(item.title, "Ava replied in a thread");
    assert_eq!(item.preview, "Replied in a thread");
    assert_eq!(item.parent_message_id.as_deref(), Some("parent"));
    assert!(!item.is_mention, "the Mentions count leaves it out");
}
