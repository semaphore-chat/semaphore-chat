//! The list's stories, drawn by `rig-shot`. Each is a fixed set of rows at a fixed time.

use super::OpenFailure;
use super::actions::{ListPermissions, MessageAction};
use super::fixture::{self, Body, FixtureMedia, NOW_MS};
use super::format::TimeFormat;
use super::media::{MediaRef, MediaSource};
use super::row::ReplyPreview;
use super::selection::{Pos, Selection};
use super::view::{ListData, ListOptions, ListStatus, MessageList, Page, init};
use crate::stories::{Story, StoryEnv};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{
    AttachmentKind, AttachmentView, MessageRow, ReactionUsers, ReplyToView, SegKind, TextStyle,
    UnreadMarker, quote_author_mark, quote_author_name,
};
use semaphore_core::scenario::ScenarioViews;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// Holds a story to a phone's width, whatever the window's.
struct NarrowFrame {
    view: AnyView,
}

impl Render for NarrowFrame {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .bg(rgb(0x000000))
            .child(div().w(px(390.)).h_full().child(self.view.clone()))
    }
}

fn narrow(view: AnyView, cx: &mut App) -> AnyView {
    cx.new(|_| NarrowFrame { view }).into()
}

/// One story's list.
struct StoryList {
    rows: Vec<MessageRow>,
    replies: HashMap<i64, ReplyPreview>,
    status: ListStatus,
    now_ms: i64,
    selection: Option<Selection>,
    /// The row to start at. The list starts at its tail otherwise.
    top_seq: Option<i64>,
    /// "Load images from other sites" (off, as the list starts).
    third_party: bool,
    /// Room under the last row (`MessageList::set_bottom_room`).
    bottom_room: Option<f32>,
    direct_message: bool,
    /// A source other than the fixture's (the default).
    media: Option<Rc<dyn MediaSource>>,
}

impl StoryList {
    fn new(rows: Vec<MessageRow>) -> Self {
        Self {
            rows,
            replies: HashMap::new(),
            status: ListStatus::Ready,
            now_ms: NOW_MS,
            selection: None,
            top_seq: None,
            third_party: false,
            bottom_room: None,
            direct_message: false,
            media: None,
        }
    }

    fn view(self, cx: &mut App) -> AnyView {
        init(cx);
        let view = cx.new(|cx| {
            let mut list = MessageList::new(
                ListData {
                    me_id: fixture::me().id,
                    rows: self.rows,
                    replies: self.replies,
                    status: self.status,
                },
                self.media
                    .unwrap_or_else(|| Rc::new(FixtureMedia::new()) as Rc<dyn MediaSource>),
                ListOptions {
                    time: TimeFormat::fixed(self.now_ms),
                    scrollbar: false,
                    ..ListOptions::default()
                },
                cx,
            );
            list.set_direct_message(self.direct_message, cx);
            list.set_selection(self.selection, cx);
            list.set_third_party_media(self.third_party, cx);
            if let Some(room) = self.bottom_room {
                list.set_bottom_room(px(room), cx);
            }
            if let Some(seq) = self.top_seq {
                list.scroll_to_seq(seq, 0.);
            }
            list
        });
        view.into()
    }
}

/// The conversation at its attachments, with the window's players: the recording and the clip
/// play inline (a fake engine), the log stays a file, and an AVI keeps the plain video row.
fn attachment_players(window: &mut Window, cx: &mut App) -> AnyView {
    use crate::player::Players;
    use crate::player::fake::{FakeOpener, Script};
    use semaphore_core::model::{AttachmentKind, AttachmentView};
    init(cx);
    let (mut rows, replies) = fixture::conversation();
    let first = rows
        .iter()
        .position(|row| row.display.contains("Logs and a recording"))
        .expect("the attachments row");
    if let Some(video) = rows.get_mut(first + 1) {
        video.attachments.push(AttachmentView {
            file_id: "file-old.avi".into(),
            filename: "old-capture.avi".into(),
            mime_type: "video/x-msvideo".into(),
            size_bytes: 9_437_184,
            kind: AttachmentKind::Video,
            has_thumbnail: false,
            width: None,
            height: None,
        });
        video.revision += 1;
    }
    let top = rows[first].seq;
    let (opener, _) = FakeOpener::rc(Script::audio());
    let players = Players::new(
        crate::kit::story_server(),
        opener,
        crate::voice::VideoFrames::for_window(window),
    );
    cx.new(|cx| {
        let list = MessageList::new(
            ListData {
                me_id: fixture::me().id,
                rows,
                replies,
                status: ListStatus::Ready,
            },
            Rc::new(FixtureMedia::new()),
            ListOptions {
                time: TimeFormat::fixed(NOW_MS),
                scrollbar: false,
                players: Some(players),
            },
            cx,
        );
        list.scroll_to_seq(top, 0.);
        list
    })
    .into()
}

/// A replay clip in the channel: "Replay clip - 60s (15MB)" with the clip itself, a video with no
/// measured size and no thumbnail (as the clip service posts it), then another author's message.
/// The clip's tile at rest is the case the owner read as an empty band in the dark theme.
fn replay_clip(window: &mut Window, cx: &mut App) -> AnyView {
    use crate::player::Players;
    use crate::player::fake::{FakeOpener, Script};
    use semaphore_core::model::{AttachmentKind, AttachmentView};
    init(cx);
    let ava = fixture::user("u-ava", "ava", Some("Ava Chen"));
    let sam = fixture::user("u-sam", "sam", Some("Sam Rivera"));
    let mut clip = fixture::message(
        1,
        ava,
        NOW_MS - 2 * MINUTE,
        Body::default().text("Replay clip - 60s (15MB)"),
    );
    clip.id = Some("m-replay-clip".into());
    clip.display = "Replay clip - 60s (15MB)".into();
    clip.attachments = vec![AttachmentView {
        file_id: "file-replay-clip".into(),
        filename: "replay-2026-12-01.mp4".into(),
        mime_type: "video/mp4".into(),
        size_bytes: 15_728_640,
        kind: AttachmentKind::Video,
        has_thumbnail: false,
        width: None,
        height: None,
    }];
    let after = fixture::message(
        2,
        sam,
        NOW_MS - MINUTE,
        Body::default().text("Got it, thanks."),
    );
    let rows = vec![clip, after];
    let (opener, _) = FakeOpener::rc(Script::audio());
    let players = Players::new(
        crate::kit::story_server(),
        opener,
        crate::voice::VideoFrames::for_window(window),
    );
    cx.new(|cx| {
        let list = MessageList::new(
            ListData {
                me_id: fixture::me().id,
                rows,
                replies: HashMap::new(),
                status: ListStatus::Ready,
            },
            Rc::new(FixtureMedia::new()),
            ListOptions {
                time: TimeFormat::fixed(NOW_MS),
                scrollbar: false,
                players: Some(players),
            },
            cx,
        );
        list.scroll_to_seq(1, 0.);
        list
    })
    .into()
}

/// The busiest conversation in a scenario, oldest first.
fn busiest(views: &ScenarioViews) -> Option<&Vec<MessageRow>> {
    views
        .messages
        .iter()
        .map(|(_, rows)| rows)
        .max_by_key(|rows| rows.len())
}

/// A real exported scenario when U3's are here, else the hand-written one.
fn from_scenario(env: &StoryEnv, cx: &mut App) -> AnyView {
    let rows = env
        .scenario("showcase")
        .ok()
        .and_then(|views| busiest(&views).cloned());
    match rows {
        Some(rows) => {
            let now_ms = rows.last().map_or(NOW_MS, |row| row.sent_at_ms);
            StoryList {
                now_ms,
                ..StoryList::new(rows)
            }
            .view(cx)
        }
        None => conversation(None, cx),
    }
}

/// Files on their way: one mid-upload, one refused with its reason, and one the server still waits
/// for from another client.
fn uploads(cx: &mut App) -> AnyView {
    use semaphore_core::model::{ErrorView, UploadView};
    let mut row = fixture::message(
        1,
        fixture::me(),
        NOW_MS,
        fixture::Body::default().text("the files"),
    );
    row.client_nonce = Some("nonce-1".into());
    row.pending_attachments = 5;
    row.uploads = vec![
        UploadView {
            id: 4,
            name: "beach.png".into(),
            size_bytes: 2_100_000,
            sent_bytes: 700_000,
            failed: None,
        },
        UploadView {
            id: 1,
            name: "holiday-photos.zip".into(),
            size_bytes: 8_400_000,
            sent_bytes: 3_150_000,
            failed: None,
        },
        UploadView {
            id: 3,
            name: "waiting-its-turn.pdf".into(),
            size_bytes: 120_000,
            sent_bytes: 0,
            failed: None,
        },
        UploadView {
            id: 2,
            name: "a-very-large-recording-of-the-whole-meeting.mp4".into(),
            size_bytes: 52_000_000,
            sent_bytes: 0,
            failed: Some(ErrorView {
                code: "PAYLOAD_TOO_LARGE".into(),
                message: "File too large".into(),
                retryable: false,
                retry_after_ms: None,
            }),
        },
    ];
    StoryList {
        media: Some(Rc::new(
            SentPicture(super::media_stories::StoryMedia::new()),
        )),
        ..StoryList::new(vec![row])
    }
    .view(cx)
}

/// The fixture media, with the composer's preview of `beach.png` kept for its upload.
struct SentPicture(super::media_stories::StoryMedia);

impl MediaSource for SentPicture {
    fn attachment(&self, attachment: &AttachmentView) -> MediaRef {
        self.0.attachment(attachment)
    }
    fn emoji(&self, emoji_id: &str) -> MediaRef {
        self.0.emoji(emoji_id)
    }
    fn avatar(&self, file_id: &str) -> MediaRef {
        self.0.avatar(file_id)
    }
    fn upload_preview(&self, name: &str, _: u64) -> Option<Arc<RenderImage>> {
        match name {
            "beach.png" => Some(super::media_stories::animated(96, 96, 1, [56, 140, 200])),
            _ => None,
        }
    }
}

/// An older and a newer page both on their way (only one is at a time, in the app).
fn loading_pages(cx: &mut App) -> AnyView {
    let view = StoryList::new(fixture::long_content()).view(cx);
    if let Ok(list) = view.clone().downcast::<MessageList>() {
        list.update(cx, |list, cx| {
            list.set_loading_page(Page::Older, true, cx);
            list.set_loading_page(Page::Newer, true, cx);
        });
    }
    view
}

/// A link preview with its third-party image, which the app loads only when allowed. The fixture
/// source has none, so this draws the card without it, as the default does.
fn link_preview(cx: &mut App) -> AnyView {
    use semaphore_core::model::LinkPreviewView;
    let mut row = fixture::message(
        1,
        fixture::user("u-ava", "ava", Some("Ava Chen")),
        NOW_MS,
        fixture::Body::default().link("https://example.com/post", "https://example.com/post"),
    );
    row.link_previews = vec![LinkPreviewView {
        url: "https://example.com/post".into(),
        title: Some("A post with a long title that runs on past the width of the card".into()),
        description: Some("The description wraps to two lines at most, and anything more is cut off with an ellipsis so the card stays short.".into()),
        image_url: Some("https://example.com/cover.png".into()),
        image_host: Some("example.com".into()),
        site_name: Some("Example".into()),
        favicon_url: None,
        author_name: None,
    }];
    // Allowed, with a source that has no such picture: the card as it was before the setting.
    StoryList {
        third_party: true,
        ..StoryList::new(vec![row])
    }
    .view(cx)
}

/// Links as drawn: each by its checked label (a lookalike host as punycode), and the refused ones
/// (`javascript:`, a user name and password) as plain text. The selection runs through the
/// lookalike, highlighting its label.
fn checked_links(cx: &mut App) -> AnyView {
    let ava = fixture::user("u-ava", "ava", Some("Ava Chen"));
    let lookalike = "https://\u{0430}pple.com/login";
    let rows = vec![
        fixture::message(
            1,
            ava.clone(),
            NOW_MS - 240_000,
            fixture::Body::default()
                .text("the notes are at ")
                .link("https://example.com/notes", "https://example.com/notes")
                .text(" if you need them"),
        ),
        fixture::message(
            2,
            ava.clone(),
            NOW_MS - 180_000,
            fixture::Body::default()
                .text("log in here: ")
                .link(lookalike, lookalike)
                .text(" before friday"),
        ),
        fixture::message(
            3,
            fixture::me(),
            NOW_MS - 120_000,
            fixture::Body::default()
                .text("not a link: ")
                .link("javascript:alert(1)", "javascript:alert(1)")
                .text(" and ")
                .link(
                    "https://user:pw@example.com/",
                    "https://user:pw@example.com/",
                ),
        ),
    ];
    let selection = Selection {
        anchor: Pos { seq: 2, byte: 4 },
        cursor: Pos {
            seq: 2,
            byte: 13 + lookalike.len() as u32 + 7,
        },
    };
    StoryList {
        selection: Some(selection),
        ..StoryList::new(rows)
    }
    .view(cx)
}

/// Link labels draw in a left-to-right isolate: words with an unpaired right-to-left override
/// before a link (`pay at <RLO>https://evil.example/moc.knab//:sptth`) leave the label reading as
/// written, and a mention reads as written after one too.
fn links_bidi(cx: &mut App) -> AnyView {
    let ava = fixture::user("u-ava", "ava", Some("Ava Chen"));
    let evil = "https://evil.example/moc.knab//:sptth";
    let rows = vec![
        fixture::message(
            1,
            ava.clone(),
            NOW_MS - 120_000,
            fixture::Body::default()
                .text("pay at \u{202E}")
                .link(evil, evil)
                .text(" today"),
        ),
        fixture::message(
            2,
            ava,
            NOW_MS - 60_000,
            fixture::Body::default()
                .text("\u{202E}ask ")
                .mention("@alexk", &fixture::me().id)
                .text(" about it"),
        ),
    ];
    StoryList::new(rows).view(cx)
}

/// Mentions side by side, of the reader and of others, and in a narrow column: each chip keeps
/// its room around the name, and two a space apart never touch.
fn mentions(cx: &mut App) -> AnyView {
    let ava = fixture::user("u-ava", "ava", Some("Ava Chen"));
    let me = fixture::me().id;
    let rows = vec![
        fixture::message(
            1,
            ava.clone(),
            NOW_MS - 120_000,
            fixture::Body::default()
                .mention("@sam", "u-sam")
                .text(" ")
                .mention("@priya", "u-priya")
                .text(" ")
                .mention("@alexk", &me)
                .text(" are we on for friday?"),
        ),
        fixture::message(
            2,
            ava,
            NOW_MS - 60_000,
            fixture::Body::default()
                .text("ping ")
                .mention("@kwakwakwakwakwakwakwa", "u-k")
                .text(" and ")
                .mention("@W", "u-w")
                .text(", then ")
                .seg(
                    "#general",
                    SegKind::ChannelMention {
                        channel_id: "c-general".into(),
                        community_id: Some("comm".into()),
                    },
                    TextStyle::default(),
                ),
        ),
    ];
    StoryList::new(rows).view(cx)
}

/// Channel mentions: a visible one is a link to its channel, and a hidden one reads
/// `#private-channel` in dim italic and does nothing.
fn channel_mentions(cx: &mut App) -> AnyView {
    let ava = fixture::user("u-ava", "ava", Some("Ava Chen"));
    let rows = vec![fixture::message(
        1,
        ava,
        NOW_MS - 60_000,
        fixture::Body::default()
            .text("Ask in ")
            .seg(
                "#general",
                SegKind::ChannelMention {
                    channel_id: "c-general".into(),
                    community_id: Some("comm".into()),
                },
                TextStyle::default(),
            )
            .text(" or ")
            .seg(
                "#private-channel",
                SegKind::ChannelMention {
                    channel_id: "c-secret".into(),
                    community_id: None,
                },
                TextStyle::default(),
            )
            .text(" for the details."),
    )];
    StoryList::new(rows).view(cx)
}

/// The list in a ChatPane while someone is typing: the typing line floats in the room the list
/// keeps under its last row, never over it.
fn chat_pane_typing(cx: &mut App) -> AnyView {
    struct Pane {
        list: AnyView,
    }
    impl Render for Pane {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                crate::kit::ChatPane::new("story-chat")
                    .typing(crate::kit::TypingLine::new(["Ava Chen"]))
                    .composer(div().h(px(64.)))
                    .list(self.list.clone()),
            )
        }
    }
    let (rows, replies) = fixture::conversation();
    let list = StoryList {
        replies,
        bottom_room: Some(crate::kit::TypingLine::HEIGHT),
        ..StoryList::new(rows)
    }
    .view(cx);
    cx.new(|_| Pane { list }).into()
}

fn conversation(top_seq: Option<i64>, cx: &mut App) -> AnyView {
    let (views, replies) = fixture::scenario();
    let rows = busiest(&views).cloned().unwrap_or_default();
    StoryList {
        replies,
        top_seq,
        ..StoryList::new(rows)
    }
    .view(cx)
}

/// Three days in one channel, several authors, with every day boundary mid-list: the owner's
/// report (4:19 PM → 1:04 AM, 4:15 PM → 2:54 PM) put in a fixed conversation.
fn day_boundaries(cx: &mut App) -> AnyView {
    const DAY: i64 = 24 * 60 * MINUTE;
    // Nov 29 4:19 PM, Nov 30 1:04 AM, Nov 30 4:15 PM, Dec 1 2:54 PM, on a clock at Dec 1 6:00 PM
    // (UTC, as stories are), so the labels read "Sunday, November 29", "Yesterday" and "Today".
    let now = NOW_MS + 26 * DAY + 108 * MINUTE;
    let ava = fixture::user("u-ava", "ava", Some("Ava Chen"));
    let ben = fixture::user("u-ben", "ben", None);
    let cleo = fixture::user("u-cleo", "cleo", Some("Cleo"));
    let rows = vec![
        fixture::message(
            1,
            ava.clone(),
            NOW_MS + 24 * DAY + 7 * MINUTE,
            Body::default().text("Deploy notes are up. Shout if I missed anything."),
        ),
        fixture::message(
            2,
            ben.clone(),
            NOW_MS + 24 * DAY + 9 * MINUTE,
            Body::default().text("Looks good to me."),
        ),
        fixture::message(
            3,
            cleo.clone(),
            NOW_MS + 25 * DAY - 908 * MINUTE,
            Body::default().text("Late here, but I read it over."),
        ),
        fixture::message(
            4,
            ava,
            NOW_MS + 25 * DAY + 3 * MINUTE,
            Body::default().text("Morning. The replay clip is up too."),
        ),
        fixture::message(
            5,
            fixture::me(),
            NOW_MS + 25 * DAY + 5 * MINUTE,
            Body::default().text("Watched it, nice work."),
        ),
        fixture::message(
            6,
            ben,
            NOW_MS + 26 * DAY - 78 * MINUTE,
            Body::default().text("Anyone around for a quick call?"),
        ),
        fixture::message(
            7,
            cleo,
            NOW_MS + 26 * DAY - 76 * MINUTE,
            Body::default().text("Give me five minutes."),
        ),
    ];
    StoryList {
        now_ms: now,
        ..StoryList::new(rows)
    }
    .view(cx)
}

fn with_selection(cx: &mut App) -> AnyView {
    let (rows, replies) = fixture::conversation();
    let at = |contains: &str| {
        rows.iter()
            .find(|row| row.display.contains(contains))
            .map_or(0, |row| row.seq)
    };
    // Mid-word in one row, through a mention, styled runs, emoji and a code block, to mid-reply.
    let selection = Selection {
        anchor: Pos {
            seq: at("voice bug"),
            byte: 13,
        },
        cursor: Pos {
            seq: at("token expiring"),
            byte: 22,
        },
    };
    StoryList {
        replies,
        selection: Some(selection),
        top_seq: Some(selection.anchor.seq),
        ..StoryList::new(rows)
    }
    .view(cx)
}

fn missing_images(cx: &mut App) -> AnyView {
    // Ids the fixture media doesn't know: a failed load, in the boxes a real one would fill.
    let (mut rows, replies) = fixture::conversation();
    for row in &mut rows {
        for attachment in &mut row.attachments {
            attachment.file_id = format!("missing-{}", attachment.file_id);
            attachment.width = None;
            attachment.height = None;
        }
    }
    rows.retain(|row| !row.attachments.is_empty());
    StoryList {
        replies,
        ..StoryList::new(rows)
    }
    .view(cx)
}

const MINUTE: i64 = 60_000;

/// Pictures for the shape stories, at each attachment's aspect (the tiny one at its exact size), so
/// a box is judged by what a real file or thumbnail would fill it with. Nothing is fetched.
struct ShapeMedia {
    fixture: FixtureMedia,
    shapes: HashMap<&'static str, Arc<RenderImage>>,
}

impl ShapeMedia {
    fn new() -> Self {
        let mut shapes = HashMap::new();
        // Smaller bytes of the same shape: the canvas fits them to the box exactly, as it would a
        // thumbnail.
        shapes.insert(
            "img-shape-portrait",
            super::media_stories::animated(300, 600, 1, [99, 102, 241]),
        );
        shapes.insert(
            "img-shape-panorama",
            super::media_stories::animated(600, 100, 1, [20, 184, 166]),
        );
        shapes.insert(
            "img-shape-square",
            super::media_stories::animated(200, 200, 1, [244, 63, 94]),
        );
        shapes.insert(
            "img-shape-unsized",
            super::media_stories::animated(160, 100, 1, [245, 158, 11]),
        );
        shapes.insert(
            "img-shape-tiny",
            super::media_stories::animated(40, 30, 1, [34, 197, 94]),
        );
        Self {
            fixture: FixtureMedia::new(),
            shapes,
        }
    }
}

impl MediaSource for ShapeMedia {
    fn attachment(&self, attachment: &AttachmentView) -> MediaRef {
        self.shapes.get(attachment.file_id.as_str()).map_or_else(
            || self.fixture.attachment(attachment),
            |image| MediaRef::Ready(image.clone()),
        )
    }

    fn emoji(&self, emoji_id: &str) -> MediaRef {
        self.fixture.emoji(emoji_id)
    }

    fn avatar(&self, file_id: &str) -> MediaRef {
        self.fixture.avatar(file_id)
    }
}

/// An image attachment as the server sends it: its pixel size when it measured one, and whether it
/// made a thumbnail.
fn image(
    file_id: &str,
    filename: &str,
    size: Option<(u32, u32)>,
    has_thumbnail: bool,
) -> AttachmentView {
    AttachmentView {
        file_id: file_id.into(),
        filename: filename.into(),
        mime_type: "image/png".into(),
        size_bytes: 482_133,
        kind: AttachmentKind::Image,
        has_thumbnail,
        width: size.map(|(width, _)| width),
        height: size.map(|(_, height)| height),
    }
}

/// The four picture shapes the server sends — a portrait, a panorama, a square and one it never
/// measured. `has_thumbnail` decides which file the app fetches, not the box: the two stories differ
/// only in that flag. The portrait is its own message, so its box follows the image's own width and
/// height (200 × 400, the max height); the other three share one, in the 250-wide cells a message
/// with several files gets.
fn image_shapes(has_thumbnail: bool, cx: &mut App) -> AnyView {
    init(cx);
    let author = fixture::user("u-cleo", "cleo", Some("Cleo"));
    let mut portrait = fixture::message(
        1,
        author.clone(),
        NOW_MS - 6 * MINUTE,
        fixture::Body::default().text("A portrait, 600 × 1200."),
    );
    portrait.attachments = vec![image(
        "img-shape-portrait",
        "portrait.png",
        Some((600, 1200)),
        has_thumbnail,
    )];
    let mut others = fixture::message(
        2,
        author,
        NOW_MS - 5 * MINUTE,
        fixture::Body::default().text("A panorama, a square, and one the server never measured."),
    );
    others.attachments = vec![
        image(
            "img-shape-panorama",
            "panorama.png",
            Some((3000, 500)),
            has_thumbnail,
        ),
        image(
            "img-shape-square",
            "square.png",
            Some((800, 800)),
            has_thumbnail,
        ),
        image("img-shape-unsized", "unsized.png", None, has_thumbnail),
    ];
    image_list(vec![portrait, others], cx)
}

/// A 40 × 30 picture: drawn at its own size, not stretched to a box's width.
fn image_tiny(cx: &mut App) -> AnyView {
    init(cx);
    let mut row = fixture::message(
        1,
        fixture::user("u-cleo", "cleo", Some("Cleo")),
        NOW_MS - 5 * MINUTE,
        fixture::Body::default().text("A 40 × 30 picture, drawn at its size."),
    );
    row.attachments = vec![image("img-shape-tiny", "tiny.png", Some((40, 30)), true)];
    image_list(vec![row], cx)
}

/// One row's list over the shape pictures, starting at its first row.
fn image_list(rows: Vec<MessageRow>, cx: &mut App) -> AnyView {
    let top = rows.first().map_or(0, |row| row.seq);
    cx.new(|cx| {
        let list = MessageList::new(
            ListData {
                me_id: fixture::me().id,
                rows,
                replies: HashMap::new(),
                status: ListStatus::Ready,
            },
            Rc::new(ShapeMedia::new()),
            ListOptions {
                time: TimeFormat::fixed(NOW_MS),
                scrollbar: false,
                ..ListOptions::default()
            },
            cx,
        );
        list.scroll_to_seq(top, 0.);
        list
    })
    .into()
}

const MEMBER: ListPermissions = ListPermissions {
    reply: true,
    react: true,
    threads: true,
    pin: false,
    unpin: false,
    remove_any: false,
};

const MODERATOR: ListPermissions = ListPermissions {
    pin: true,
    unpin: true,
    remove_any: true,
    ..MEMBER
};

type Setup = fn(&mut MessageList, &mut Window, &mut Context<MessageList>);

fn unread_bar_story(
    rows: Vec<MessageRow>,
    marker: UnreadMarker,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    let view = actions_story_rows(rows, MEMBER, |_, _, _| {}, window, cx);
    if let Ok(list) = view.clone().downcast::<MessageList>() {
        list.update(cx, |list, cx| list.set_unread_marker(Some(&marker), cx));
    }
    view
}

/// The action fixture with `permissions`, then whatever `setup` opens or hovers.
fn actions_story(
    permissions: ListPermissions,
    setup: Setup,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    actions_story_rows(fixture::actions(), permissions, setup, window, cx)
}

fn actions_story_rows(
    rows: Vec<MessageRow>,
    permissions: ListPermissions,
    setup: Setup,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    init(cx);
    cx.new(|cx| {
        let mut list = MessageList::new(
            ListData {
                me_id: fixture::me().id,
                rows,
                replies: HashMap::new(),
                status: ListStatus::Ready,
            },
            Rc::new(FixtureMedia::new()),
            ListOptions {
                time: TimeFormat::fixed(NOW_MS),
                scrollbar: false,
                ..ListOptions::default()
            },
            cx,
        );
        list.set_permissions(permissions, cx);
        setup(&mut list, window, cx);
        list
    })
    .into()
}

fn names(count: usize) -> ReactionUsers {
    let all = [
        ("u-ben", "ben", None),
        ("u-cleo", "cleo", Some("Cleo")),
        ("u-me", "me", Some("You")),
    ];
    ReactionUsers {
        users: all[..count]
            .iter()
            .map(|(id, username, display)| fixture::user(id, username, *display))
            .collect(),
        more: 0,
    }
}

fn action_stories() -> Vec<Story> {
    vec![
        Story::new("messages-toolbar-member", |_, window, cx| {
            actions_story(
                MEMBER,
                |list, _, cx| list.set_hovered(Some(1), cx),
                window,
                cx,
            )
        }),
        Story::new("messages-toolbar-mine", |_, window, cx| {
            actions_story(
                MEMBER,
                |list, _, cx| list.set_hovered(Some(3), cx),
                window,
                cx,
            )
        }),
        Story::new("messages-toolbar-moderator", |_, window, cx| {
            actions_story(
                MODERATOR,
                |list, _, cx| list.set_hovered(Some(2), cx),
                window,
                cx,
            )
        }),
        Story::new("messages-toolbar-read-only", |_, window, cx| {
            actions_story(
                ListPermissions::default(),
                |list, _, cx| list.set_hovered(Some(3), cx),
                window,
                cx,
            )
        }),
        Story::new("messages-delete-staged", |_, window, cx| {
            actions_story(
                MEMBER,
                |list, window, cx| {
                    list.run_action(3, MessageAction::Delete, Point::default(), window, cx)
                },
                window,
                cx,
            )
        }),
        Story::new("messages-menu-member", |_, window, cx| {
            actions_story(
                MEMBER,
                |list, _, cx| list.open_menu(1, point(px(320.), px(60.)), cx),
                window,
                cx,
            )
        }),
        Story::new("messages-menu-mine", |_, window, cx| {
            actions_story(
                MEMBER,
                |list, _, cx| list.open_menu(3, point(px(320.), px(200.)), cx),
                window,
                cx,
            )
        }),
        Story::new("messages-menu-moderator", |_, window, cx| {
            actions_story(
                MODERATOR,
                |list, _, cx| list.open_menu(2, point(px(320.), px(120.)), cx),
                window,
                cx,
            )
        }),
        Story::new("messages-remove-dialog", |_, window, cx| {
            actions_story(
                MODERATOR,
                |list, window, cx| list.open_remove_dialog(1, window, cx),
                window,
                cx,
            )
        }),
        Story::new("messages-editing", |_, window, cx| {
            actions_story(
                MEMBER,
                |list, window, cx| {
                    let editor = crate::composer::edit_composer_for_story(window, cx).into();
                    list.set_editing(Some((4, editor)), cx);
                },
                window,
                cx,
            )
        }),
        Story::new("messages-removed-moderator", |_, window, cx| {
            actions_story(MODERATOR, |_, _, _| {}, window, cx)
        }),
        Story::new("messages-unread-divider", |_, window, cx| {
            actions_story(
                MEMBER,
                |list, _, cx| {
                    let after = fixture::actions().into_iter().find(|row| row.seq == 3);
                    let marker = UnreadMarker {
                        after_message_id: after.and_then(|row| row.id).unwrap_or_default(),
                        after_seq: Some(3),
                        unread_count: 3,
                        mention_count: 1,
                    };
                    list.set_unread_marker(Some(&marker), cx);
                },
                window,
                cx,
            )
        }),
        Story::new("messages-unread-bar", |_, window, cx| {
            // At the newest of a long history, the first unread far above.
            let rows = crate::messages::synth::rows(1, 60);
            let first = rows.first().expect("rows");
            let marker = UnreadMarker {
                after_message_id: first.id.clone().unwrap_or_default(),
                after_seq: Some(first.seq),
                unread_count: 12,
                mention_count: 0,
            };
            unread_bar_story(rows, marker, window, cx)
        }),
        Story::new("messages-unread-bar-unloaded", |_, window, cx| {
            let marker = UnreadMarker {
                after_message_id: "before-these-rows".into(),
                after_seq: None,
                unread_count: 40,
                mention_count: 0,
            };
            unread_bar_story(crate::messages::synth::rows(1, 60), marker, window, cx)
        }),
        Story::new("messages-highlight", |_, window, cx| {
            actions_story(
                MEMBER,
                |list, _, cx| list.set_highlight(Some(2), cx),
                window,
                cx,
            )
        }),
        Story::new("messages-reaction-tooltip-loading", |_, window, cx| {
            actions_story(
                MEMBER,
                |list, _, cx| list.set_hovered_reaction(Some((1, "\u{1F44D}".into())), cx),
                window,
                cx,
            )
        }),
        Story::new("messages-reaction-tooltip", |_, window, cx| {
            actions_story(
                MEMBER,
                |list, _, cx| {
                    let id = fixture::actions()[0].id.clone().unwrap_or_default();
                    let mut users = names(3);
                    users.more = 4;
                    list.set_reaction_users(id, "\u{1F44D}".into(), users, cx);
                    list.set_hovered_reaction(Some((1, "\u{1F44D}".into())), cx);
                },
                window,
                cx,
            )
        }),
        Story::new("messages-sheet-narrow", |_, window, cx| {
            let view = actions_story(
                MODERATOR,
                |list, _, cx| list.open_menu(1, Point::default(), cx),
                window,
                cx,
            );
            narrow(view, cx)
        }),
        Story::new("messages-toolbar-narrow", |_, window, cx| {
            let view = actions_story(
                MEMBER,
                |list, _, cx| list.set_hovered(Some(3), cx),
                window,
                cx,
            );
            narrow(view, cx)
        }),
    ]
}

pub fn stories() -> Vec<Story> {
    let mut stories = action_stories();
    stories.extend(base_stories());
    // UM: GIFs, third-party pictures and "Seen by", in their own file.
    stories.extend(super::media_stories::stories());
    // The right-click menu's reactions and the delete-with-replies dialog.
    stories.extend(list_menu_stories());
    stories.extend(messages_s3_stories());
    stories
}

/// My own message (seq 3) with `replies` thread replies, and its delete dialog open.
fn delete_thread(replies: u32, window: &mut Window, cx: &mut App) -> AnyView {
    let mut rows = fixture::actions();
    if let Some(row) = rows.iter_mut().find(|row| row.seq == 3) {
        row.reply_count = replies;
    }
    actions_story_rows(
        rows,
        MEMBER,
        |list, window, cx| list.run_action(3, MessageAction::Delete, Point::default(), window, cx),
        window,
        cx,
    )
}

fn list_menu_stories() -> Vec<Story> {
    vec![
        Story::new("messages-delete-thread", |_, window, cx| {
            delete_thread(3, window, cx)
        }),
        Story::new("messages-delete-thread-one", |_, window, cx| {
            delete_thread(1, window, cx)
        }),
        Story::new("messages-delete-thread-narrow", |_, window, cx| {
            let view = delete_thread(3, window, cx);
            narrow(view, cx)
        }),
        // Someone else's message with a reaction of mine: its emoji is selected in the row.
        Story::new("messages-menu-reacted", |_, window, cx| {
            let mut rows = fixture::actions();
            if let Some(row) = rows.iter_mut().find(|row| row.seq == 1) {
                row.reactions = vec![semaphore_core::model::ReactionView {
                    emoji: "\u{1F44D}".into(),
                    count: 2,
                    me: true,
                    user_ids: vec![fixture::me().id],
                    custom_emoji_id: None,
                }];
            }
            actions_story_rows(
                rows,
                MEMBER,
                |list, _, cx| list.open_menu(1, point(px(320.), px(60.)), cx),
                window,
                cx,
            )
        }),
    ]
}

fn base_stories() -> Vec<Story> {
    vec![
        Story::new("messages-conversation", |_, _, cx| conversation(None, cx)),
        Story::new("messages-attachment-players", |_, window, cx| {
            attachment_players(window, cx)
        }),
        Story::new("messages-attachment-players-phone", |_, window, cx| {
            let view = attachment_players(window, cx);
            narrow(view, cx)
        }),
        // WT: the owner's replay clip — a video with no measured size and no thumbnail — under its
        // message, then another author's.
        Story::new("messages-replay-clip", |_, window, cx| {
            replay_clip(window, cx)
        }),
        Story::new("messages-conversation-top", |_, _, cx| {
            conversation(Some(1), cx)
        }),
        // Day boundaries in the middle of the list, not at the top: where the owner saw empty gaps.
        Story::new("messages-day-dividers", |_, _, cx| day_boundaries(cx)),
        Story::new("messages-scenario", |env, _, cx| from_scenario(env, cx)),
        Story::new("messages-empty", |_, _, cx| {
            StoryList::new(Vec::new()).view(cx)
        }),
        Story::new("messages-loading", |_, _, cx| {
            StoryList {
                status: ListStatus::Loading,
                ..StoryList::new(Vec::new())
            }
            .view(cx)
        }),
        Story::new("messages-quote-links", |_, _, cx| {
            let sam = fixture::user("u-sam", "sam", None);
            let url = "https://\u{0430}pple.com/";
            let quoted = fixture::message(
                1,
                sam.clone(),
                NOW_MS - 60_000,
                Body::default().text("see ").link(url, url),
            );
            let quoted_id = quoted.id.clone().unwrap_or_default();
            let mut reply = fixture::message(
                2,
                fixture::me(),
                NOW_MS - 30_000,
                Body::default().text("that host?"),
            );
            reply.reply_to = Some(ReplyToView {
                author_mark: String::new(),
                message_id: quoted_id,
                author: sam,
                author_name: "sam".into(),
                text: format!("see {url}"),
                deleted: false,
                closed: false,
            });
            let replies = HashMap::from([(
                2,
                ReplyPreview {
                    mark: String::new(),
                    author: "sam".into(),
                    text: format!("see {url}"),
                    deleted: false,
                },
            )]);
            StoryList {
                replies,
                ..StoryList::new(vec![quoted, reply])
            }
            .view(cx)
        }),
        // A quoted webhook post has no author: the quote reads the webhook's name, marked as an
        // app, and a long name is cut before the mark.
        Story::new("messages-quote-webhook", |_, _, cx| {
            let mut rows = Vec::new();
            let mut replies = HashMap::new();
            for (seq, name) in [
                (1, "Build bot"),
                (3, "Continuous integration bot for the release branch"),
            ] {
                let mut quoted = fixture::message(
                    seq,
                    fixture::me(),
                    NOW_MS - 60_000 + seq,
                    Body::default().text("Build 42 failed on main"),
                );
                quoted.author = Default::default();
                quoted.webhook = Some(semaphore_core::model::WebhookView {
                    id: "w1".into(),
                    name: name.into(),
                    avatar_url: None,
                });
                let mut reply = fixture::message(
                    seq + 1,
                    fixture::me(),
                    NOW_MS - 30_000 + seq,
                    Body::default().text("looking"),
                );
                let reply_to = ReplyToView {
                    message_id: quoted.id.clone().unwrap_or_default(),
                    author: Default::default(),
                    author_name: quote_author_name(Some(name), &Default::default()),
                    author_mark: quote_author_mark(Some(name)),
                    text: "Build 42 failed on main".into(),
                    deleted: false,
                    closed: false,
                };
                replies.insert(seq + 1, ReplyPreview::from(&reply_to));
                reply.reply_to = Some(reply_to);
                rows.extend([quoted, reply]);
            }
            StoryList {
                replies,
                ..StoryList::new(rows)
            }
            .view(cx)
        }),
        Story::new("messages-long", |_, _, cx| {
            StoryList::new(fixture::long_content()).view(cx)
        }),
        Story::new("messages-removed", |_, _, cx| {
            let (rows, replies) = fixture::removed();
            StoryList {
                replies,
                ..StoryList::new(rows)
            }
            .view(cx)
        }),
        Story::new("messages-narrow", |_, _, cx| {
            let view = conversation(Some(1), cx);
            narrow(view, cx)
        }),
        Story::new("messages-narrow-tail", |_, _, cx| {
            let view = conversation(None, cx);
            narrow(view, cx)
        }),
        Story::new("messages-narrow-long", |_, _, cx| {
            let view = StoryList::new(fixture::long_content()).view(cx);
            narrow(view, cx)
        }),
        Story::new("messages-failed", |_, _, cx| {
            StoryList::new(fixture::send_states()).view(cx)
        }),
        Story::new("messages-failed-reasons", |_, _, cx| {
            StoryList::new(fixture::failure_reasons()).view(cx)
        }),
        Story::new("messages-failed-reasons-narrow", |_, _, cx| {
            let view = StoryList::new(fixture::failure_reasons()).view(cx);
            narrow(view, cx)
        }),
        Story::new("messages-selection", |_, _, cx| with_selection(cx)),
        Story::new("messages-missing-images", |_, _, cx| missing_images(cx)),
        // WT: the image boxes, in every shape the server sends and with a thumbnail or without.
        Story::new("messages-images-mixed", |_, _, cx| image_shapes(true, cx)),
        Story::new("messages-images-no-thumbnail", |_, _, cx| {
            image_shapes(false, cx)
        }),
        Story::new("messages-images-tiny", |_, _, cx| image_tiny(cx)),
        Story::new("messages-images-phone", |_, _, cx| {
            let view = image_shapes(true, cx);
            narrow(view, cx)
        }),
        Story::new("messages-uploads", |_, _, cx| uploads(cx)),
        Story::new("messages-link-preview", |_, _, cx| link_preview(cx)),
        Story::new("messages-links-checked", |_, _, cx| checked_links(cx)),
        Story::new("messages-links-bidi", |_, _, cx| links_bidi(cx)),
        Story::new("messages-mentions", |_, _, cx| mentions(cx)),
        Story::new("messages-channel-mentions", |_, _, cx| channel_mentions(cx)),
        Story::new("messages-loading-pages", |_, _, cx| loading_pages(cx)),
        // A deleted custom emoji reads as its name, beside one that still has its picture.
        Story::new("messages-emoji-gone", |_, _, cx| {
            let row = fixture::message(
                1,
                fixture::me(),
                NOW_MS,
                fixture::Body::default()
                    .text("Deleted ")
                    .emoji("gone", "old_wave")
                    .text(" and still here ")
                    .emoji("wave", "wave"),
            );
            StoryList::new(vec![row]).view(cx)
        }),
        Story::new("messages-load-failed", |_, _, cx| {
            StoryList {
                status: ListStatus::Failed(OpenFailure::Other),
                ..StoryList::new(Vec::new())
            }
            .view(cx)
        }),
        Story::new("messages-not-found", |_, _, cx| {
            StoryList {
                status: ListStatus::Failed(OpenFailure::NotFound),
                ..StoryList::new(Vec::new())
            }
            .view(cx)
        }),
        Story::new("messages-no-access", |_, _, cx| {
            StoryList {
                status: ListStatus::Failed(OpenFailure::NoAccess),
                ..StoryList::new(Vec::new())
            }
            .view(cx)
        }),
        Story::new("messages-chat-pane-typing", |_, _, cx| chat_pane_typing(cx)),
        Story::new("messages-links-checked-phone", |_, _, cx| {
            let view = checked_links(cx);
            narrow(view, cx)
        }),
    ]
}

// ---- Webhook posts and custom emoji reactions (S3). ----

/// The fixture's pictures, plus a webhook's picture and a custom emoji's name.
struct HookMedia(super::media_stories::StoryMedia);

const HOOK_PICTURE: &str = "https://bots.example.com/deploy.png";

impl MediaSource for HookMedia {
    fn attachment(&self, attachment: &AttachmentView) -> MediaRef {
        self.0.attachment(attachment)
    }
    fn emoji(&self, emoji_id: &str) -> MediaRef {
        self.0.emoji(emoji_id)
    }
    fn avatar(&self, file_id: &str) -> MediaRef {
        self.0.avatar(file_id)
    }
    fn link_image(&self, url: &str) -> MediaRef {
        // Any picture the story has stands in for the bot's.
        if url == HOOK_PICTURE {
            self.0.link_image("https://blog.example.com/cover.png")
        } else {
            self.0.link_image(url)
        }
    }
    fn emoji_name(&self, emoji_id: &str) -> Option<String> {
        (emoji_id == "party").then(|| "partyparrot".to_owned())
    }
}

fn hook_post(
    seq: i64,
    id: &str,
    name: &str,
    picture: Option<&str>,
    text: &str,
    minutes_ago: i64,
) -> MessageRow {
    let mut row = fixture::message(
        seq,
        semaphore_core::model::UserView::default(),
        NOW_MS - minutes_ago * 60_000,
        Body::default().text(text),
    );
    row.webhook = Some(semaphore_core::model::WebhookView {
        id: id.into(),
        name: name.into(),
        avatar_url: picture.map(str::to_owned),
    });
    row
}

/// A person, a webhook with no picture, a long name, two posts in a row (grouped) and one under
/// another name from the same webhook (not grouped). Its picture is set but the list does not
/// allow pictures from other sites, so the initial shows.
fn webhook_story(allowed: bool, cx: &mut App) -> AnyView {
    let rows = vec![
        fixture::message(
            1,
            fixture::user("u-ava", "ava", Some("Ava Chen")),
            NOW_MS - 20 * 60_000,
            Body::default().text("Deploying now."),
        ),
        hook_post(2, "wh-1", "Deploy bot", None, "Build 412 started.", 12),
        hook_post(3, "wh-1", "Deploy bot", None, "Build 412 passed.", 11),
        hook_post(
            4,
            "wh-1",
            "Deploy bot (staging)",
            Some(HOOK_PICTURE),
            "Staging updated.",
            10,
        ),
        hook_post(
            5,
            "wh-2",
            "A webhook with a very long name that goes on and on past the width of the list",
            Some(HOOK_PICTURE),
            "Another service, same words.",
            9,
        ),
    ];
    StoryList {
        third_party: allowed,
        media: Some(Rc::new(HookMedia(super::media_stories::StoryMedia::new()))),
        ..StoryList::new(rows)
    }
    .view(cx)
}

fn custom_emoji_story(cx: &mut App) -> AnyView {
    let mut row = fixture::message(
        1,
        fixture::user("u-ava", "ava", Some("Ava Chen")),
        NOW_MS - 60_000,
        Body::default().text("Shipped it."),
    );
    row.reactions = vec![
        semaphore_core::model::ReactionView {
            emoji: "custom:party".into(),
            count: 3,
            me: true,
            user_ids: Vec::new(),
            custom_emoji_id: None,
        },
        semaphore_core::model::ReactionView {
            emoji: "custom:gone".into(),
            count: 1,
            me: false,
            user_ids: Vec::new(),
            custom_emoji_id: None,
        },
        semaphore_core::model::ReactionView {
            emoji: "\u{1F44D}".into(),
            count: 2,
            me: false,
            user_ids: Vec::new(),
            custom_emoji_id: None,
        },
    ];
    row.id = Some("msg-custom".into());
    StoryList {
        media: Some(Rc::new(HookMedia(super::media_stories::StoryMedia::new()))),
        ..StoryList::new(vec![row])
    }
    .view(cx)
}

pub fn messages_s3_stories() -> Vec<Story> {
    vec![
        Story::new("messages-webhook", |_, _, cx| webhook_story(false, cx)),
        Story::new("messages-webhook-pictures-on", |_, _, cx| {
            webhook_story(true, cx)
        }),
        Story::new("messages-webhook-phone", |_, _, cx| {
            let view = webhook_story(false, cx);
            narrow(view, cx)
        }),
        Story::new("messages-reaction-custom-emoji", |_, _, cx| {
            custom_emoji_story(cx)
        }),
    ]
}
