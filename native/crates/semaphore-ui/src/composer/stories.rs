//! The composer's stories, drawn by `rig-shot`. The composer sits at the bottom of its window, as it
//! does under the message list, so the dropdown has the room it has in the app.

use super::model::{
    Availability, ComposerMode, DraftStore, MentionSource, PendingAttachment, ReplyTarget,
};
use super::view::{Composer, ComposerConfig};
use crate::stories::{Story, StoryEnv};
use crate::theme::SemTheme;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{
    AttachmentKind, AttachmentView, Conversation, DraftMention, MentionCandidate, MentionKind,
    MessageDraft,
};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Candidates shaped as `useMentionAutocomplete` ranks them: special, then aliases, then users.
struct Fixture;

fn candidate(kind: MentionKind, id: &str, label: &str, insert: &str) -> MentionCandidate {
    MentionCandidate {
        kind,
        id: id.into(),
        label: label.into(),
        insert_text: insert.into(),
        avatar_file_id: None,
    }
}

impl MentionSource for Fixture {
    fn candidates(&self, query: &str) -> Vec<MentionCandidate> {
        let query = query.to_lowercase();
        [
            candidate(
                MentionKind::Special,
                "here",
                "Notify online members in this channel",
                "@here",
            ),
            candidate(
                MentionKind::Special,
                "channel",
                "Notify all members in this channel",
                "@channel",
            ),
            candidate(MentionKind::Alias, "a1", "3 members", "@night-crew"),
            candidate(MentionKind::User, "u1", "Ava Chen", "@ava_chen67"),
            candidate(MentionKind::User, "u2", "Ava Ibrahim", "@ava_ibrahim17"),
            candidate(MentionKind::User, "u3", "Priya Nilsson", "@priya"),
            // A right-to-left name: the list lays it out by its own direction.
            candidate(MentionKind::User, "u4", "ليلى حداد", "@layla"),
            candidate(MentionKind::Channel, "c1", "general", "#general"),
            candidate(
                MentionKind::Channel,
                "c2",
                "announcements",
                "#announcements",
            ),
        ]
        .into_iter()
        .filter(|c| {
            c.insert_text.to_lowercase().contains(&query) || c.label.to_lowercase().contains(&query)
        })
        .collect()
    }
}

struct Host {
    composer: Entity<Composer>,
    /// A fixed width, for a story of a squeezed panel; the window's otherwise.
    width: Option<f32>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(cx.sem().role.ground)
            .flex()
            .flex_col()
            .justify_end()
            .map(|root| match self.width {
                Some(width) => root
                    .items_start()
                    .child(div().w(px(width)).child(self.composer.clone())),
                None => root.child(self.composer.clone()),
            })
    }
}

fn host(
    window: &mut Window,
    cx: &mut App,
    setup: impl FnOnce(&mut Composer, &mut Window, &mut Context<Composer>),
) -> AnyView {
    host_mode(window, cx, ComposerMode::Send, "Type a message...", setup)
}

/// A composer 260 px wide, as in a narrow side panel (an edit has no padding or Send beside its
/// field, so it takes less to be narrow: 230).
fn narrow_box(
    window: &mut Window,
    cx: &mut App,
    mode: ComposerMode,
    setup: impl FnOnce(&mut Composer, &mut Window, &mut Context<Composer>),
) -> AnyView {
    let placeholder = "Message #a-channel-with-a-very-long-name-that-will-not-fit";
    let composer = new_composer(window, cx, mode, placeholder, setup);
    let edit = matches!(composer.read(cx).mode(), ComposerMode::Edit { .. });
    cx.new(|_| Host {
        composer,
        width: Some(if edit { 230. } else { 260. }),
    })
    .into()
}

/// A plain channel composer, for the shell's story of a toast over the composer.
pub(crate) fn story_composer(window: &mut Window, cx: &mut App) -> Entity<Composer> {
    new_composer(
        window,
        cx,
        ComposerMode::Send,
        "Message #general",
        |_, _, _| {},
    )
}

fn new_composer(
    window: &mut Window,
    cx: &mut App,
    mode: ComposerMode,
    placeholder: &'static str,
    setup: impl FnOnce(&mut Composer, &mut Window, &mut Context<Composer>),
) -> Entity<Composer> {
    let drafts = cx.new(|_| DraftStore::default());
    cx.new(|cx| {
        let mut composer = Composer::new(
            ComposerConfig {
                conversation: Conversation::Channel { id: "c1".into() },
                source: Rc::new(Fixture),
                drafts,
                placeholder: placeholder.into(),
                max_file_bytes: None,
                attachment_type_caps: None,
                mode,
            },
            window,
            cx,
        );
        setup(&mut composer, window, cx);
        composer
    })
}

fn host_mode(
    window: &mut Window,
    cx: &mut App,
    mode: ComposerMode,
    placeholder: &'static str,
    setup: impl FnOnce(&mut Composer, &mut Window, &mut Context<Composer>),
) -> AnyView {
    let composer = new_composer(window, cx, mode, placeholder, setup);
    cx.new(|_| Host {
        composer,
        width: None,
    })
    .into()
}

fn edit_attachment(id: &str, name: &str) -> AttachmentView {
    AttachmentView {
        file_id: id.into(),
        filename: name.into(),
        mime_type: "image/png".into(),
        size_bytes: 48_213,
        kind: AttachmentKind::Image,
        has_thumbnail: false,
        width: None,
        height: None,
    }
}

/// A message being edited: text with a mention, and optionally its files.
fn fill_edit(
    composer: &mut Composer,
    files: bool,
    window: &mut Window,
    cx: &mut Context<Composer>,
) {
    let text = "One more thing: the tray icon is blurry at 150%, @priya can you check?";
    let at = text.find("@priya").unwrap_or(0) as u32;
    let draft = MessageDraft {
        text: text.into(),
        mentions: vec![DraftMention {
            start: at,
            end: at + 6,
            kind: MentionKind::User,
            id: "u3".into(),
        }],
        ..MessageDraft::default()
    };
    let attachments = if files {
        vec![
            edit_attachment("f1", "tray-150.png"),
            edit_attachment("f2", "tray-at-200-percent-scaling-on-a-second-monitor.png"),
        ]
    } else {
        Vec::new()
    };
    composer.set_edit_content(draft, attachments, window, cx);
}

/// The composer in edit mode, for the message list's editing story.
pub(crate) fn edit_composer_for_story(window: &mut Window, cx: &mut App) -> Entity<Composer> {
    new_composer(
        window,
        cx,
        ComposerMode::Edit {
            message_id: "m-4".into(),
        },
        "",
        |c, window, cx| fill_edit(c, false, window, cx),
    )
}

const LONG: &str = "This draft runs on for a while, the way a long explanation does, so the field has to \
wrap it and keep growing.\nIt has a second paragraph too.\nAnd a third.\nFourth line.\nFifth line.\nSixth \
line.\nSeventh line.\nEighth line.\nNinth line.\nTenth line, by which point the field has hit its cap and \
scrolls, leaving the caret in view.\nEleventh.\nTwelfth.\nThirteenth.\nFourteenth.\nFifteenth.\nSixteenth, \
the last one.";

fn thumbnail() -> ImageSource {
    let width = 128;
    let mut pixels = Vec::with_capacity(width * width * 4);
    for y in 0..width {
        for x in 0..width {
            pixels.extend([(x * 2) as u8, 110, (y * 2) as u8, 255]);
        }
    }
    let buffer = image::RgbaImage::from_raw(width as u32, width as u32, pixels).expect("sized");
    let frame = image::Frame::new(buffer);
    ImageSource::Render(Arc::new(RenderImage::new(vec![frame])))
}

fn reply() -> ReplyTarget {
    ReplyTarget {
        message_id: "m1".into(),
        author_name: "Priya Nilsson".into(),
        snippet: "the original message being replied to".into(),
    }
}

fn with_files(composer: &mut Composer, window: &mut Window, cx: &mut Context<Composer>) {
    let file = |name: &str| PendingAttachment {
        name: name.to_owned().into(),
        size_bytes: Some(1024),
        source: super::model::AttachmentSource::Path(name.into()),
        preview: None,
        key: super::model::next_key(),
        is_picture: false,
    };
    composer.add_attachments(
        vec![
            file("photo.png"),
            file("quarterly-report-final-v3-really-final-this-time.pdf"),
            file("notes.txt"),
        ],
        window,
        cx,
    );
}

/// A picture with its preview, one that couldn't be decoded (the paperclip stays), a PDF and a long
/// name. The preview is set here so the story needs no file on disk.
fn with_pictures(composer: &mut Composer, window: &mut Window, cx: &mut Context<Composer>) {
    let file = |name: &str, preview: Option<ImageSource>| PendingAttachment {
        name: name.to_owned().into(),
        size_bytes: Some(1024 * 1024),
        source: super::model::AttachmentSource::Path(name.into()),
        // No decode runs: a picture here has its preview already, a broken one has given up.
        is_picture: false,
        preview,
        key: super::model::next_key(),
    };
    composer.add_attachments(
        vec![
            file("holiday.png", Some(thumbnail())),
            file("broken.png", None),
            file("itinerary.pdf", None),
            file(
                "a-photo-with-a-very-long-name-from-the-summer-trip-to-the-coast-final-v2.jpg",
                Some(thumbnail()),
            ),
        ],
        window,
        cx,
    );
}

/// Misspellings next to what is never checked: a mention, inline code, a link and a shortcode.
const SPELLING: &str = "Teh build is definately fixed @priya, run `cargo tset` and see \
https://example.com/tset :tada: Lets ship it tomorow.";

/// Types `text` with spelling on in American English and checks it at once.
fn spelled(composer: &mut Composer, text: &str, window: &mut Window, cx: &mut Context<Composer>) {
    crate::spell::Spelling::configure_now(true, vec![crate::spell::SpellLanguage::EnUs], cx);
    composer.insert_at_caret(text, window, cx);
    composer.spellcheck_now(cx);
}

fn channel(name: &str) -> Option<String> {
    Some(name.to_owned())
}

pub fn stories() -> Vec<Story> {
    fn build(
        window: &mut Window,
        cx: &mut App,
        setup: impl FnOnce(&mut Composer, &mut Window, &mut Context<Composer>),
    ) -> AnyView {
        host(window, cx, setup)
    }
    vec![
        Story::new("composer-edit", |_, window, cx| {
            host_mode(
                window,
                cx,
                ComposerMode::Edit {
                    message_id: "m-4".into(),
                },
                "",
                |c, window, cx| fill_edit(c, true, window, cx),
            )
        }),
        Story::new("composer-edit-text-only", |_, window, cx| {
            host_mode(
                window,
                cx,
                ComposerMode::Edit {
                    message_id: "m-4".into(),
                },
                "",
                |c, window, cx| fill_edit(c, false, window, cx),
            )
        }),
        Story::new("composer-edit-empty", |_, window, cx| {
            host_mode(
                window,
                cx,
                ComposerMode::Edit {
                    message_id: "m-4".into(),
                },
                "",
                |c, window, cx| c.set_edit_content(MessageDraft::default(), Vec::new(), window, cx),
            )
        }),
        Story::new("composer-edit-saving", |_, window, cx| {
            host_mode(
                window,
                cx,
                ComposerMode::Edit {
                    message_id: "m-4".into(),
                },
                "",
                |c, window, cx| {
                    fill_edit(c, true, window, cx);
                    c.save_for_story(None, window, cx);
                },
            )
        }),
        Story::new("composer-edit-failed", |_, window, cx| {
            host_mode(
                window,
                cx,
                ComposerMode::Edit {
                    message_id: "m-4".into(),
                },
                "",
                |c, window, cx| {
                    fill_edit(c, true, window, cx);
                    c.save_for_story(Some("You can't edit this message."), window, cx);
                },
            )
        }),
        Story::new("composer-thread-denied", |_, window, cx| {
            host_mode(
                window,
                cx,
                ComposerMode::Thread,
                "Reply...",
                |c, window, cx| {
                    c.set_availability(
                        Availability::NoPermission {
                            channel_name: Some("announcements".into()),
                        },
                        window,
                        cx,
                    );
                },
            )
        }),
        Story::new("composer-thread", |_, window, cx| {
            host_mode(window, cx, ComposerMode::Thread, "Reply...", |_, _, _| {})
        }),
        Story::new("composer-thread-text", |_, window, cx| {
            host_mode(
                window,
                cx,
                ComposerMode::Thread,
                "Reply...",
                |c, window, cx| c.insert_at_caret("agreed, @pri", window, cx),
            )
        }),
        Story::new("composer-empty", |_: &StoryEnv, window, cx| {
            build(window, cx, |_, _, _| {})
        }),
        Story::new("composer-long-text", |_, window, cx| {
            build(window, cx, |c, window, cx| {
                c.insert_at_caret(LONG, window, cx)
            })
        }),
        Story::new("composer-mention-open", |_, window, cx| {
            build(window, cx, |c, window, cx| {
                c.insert_at_caret("hey @a", window, cx)
            })
        }),
        Story::new("composer-mention-channels", |_, window, cx| {
            build(window, cx, |c, window, cx| {
                c.insert_at_caret("see #", window, cx)
            })
        }),
        Story::new("composer-reply", |_, window, cx| {
            build(window, cx, |c, window, cx| {
                c.set_reply(Some(reply()), window, cx)
            })
        }),
        Story::new("composer-attachments", |_, window, cx| {
            build(window, cx, with_pictures)
        }),
        Story::new("composer-attachments-narrow", |_, window, cx| {
            let composer = new_composer(
                window,
                cx,
                ComposerMode::Send,
                "Type a message...",
                with_pictures,
            );
            cx.new(|_| Host {
                composer,
                width: Some(280.),
            })
            .into()
        }),
        // A box too narrow for the text beside the buttons: the text takes a row of its own.
        Story::new("composer-stacked-empty", |_, window, cx| {
            narrow_box(window, cx, ComposerMode::Send, |_, _, _| {})
        }),
        Story::new("composer-stacked-long-text", |_, window, cx| {
            narrow_box(window, cx, ComposerMode::Send, |c, window, cx| {
                c.insert_at_caret(LONG, window, cx)
            })
        }),
        Story::new("composer-stacked-edit", |_, window, cx| {
            narrow_box(
                window,
                cx,
                ComposerMode::Edit {
                    message_id: "m1".into(),
                },
                |c, window, cx| fill_edit(c, false, window, cx),
            )
        }),
        Story::new("composer-reply-files-draft", |_, window, cx| {
            build(window, cx, |c, window, cx| {
                c.set_reply(Some(reply()), window, cx);
                with_files(c, window, cx);
                c.insert_at_caret("a draft with everything at once", window, cx);
            })
        }),
        Story::new("composer-slowmode", |_, window, cx| {
            build(window, cx, |c, window, cx| {
                c.insert_at_caret("waiting my turn", window, cx);
                let line = semaphore_core::wording::slowmode_line(42_000);
                c.set_slowmode_wait(Rc::new(move || Some(line.clone())), window, cx);
            })
        }),
        Story::new("composer-denied", |_, window, cx| {
            build(window, cx, |c, window, cx| {
                c.set_availability(
                    Availability::NoPermission {
                        channel_name: channel("general"),
                    },
                    window,
                    cx,
                )
            })
        }),
        Story::new("composer-read-only", |_, window, cx| {
            build(window, cx, |c, window, cx| {
                c.set_availability(
                    Availability::ReadOnly {
                        channel_name: channel("announcements"),
                        posting_roles: vec!["Moderator".into(), "Admin".into()],
                    },
                    window,
                    cx,
                )
            })
        }),
        Story::new("composer-timed-out", |_, window, cx| {
            build(window, cx, |c, window, cx| {
                let until = cx.background_executor().now() + Duration::from_secs(12 * 60);
                c.set_availability(
                    Availability::TimedOut {
                        until: Some(until),
                        reason: Some("Spamming the channel".into()),
                    },
                    window,
                    cx,
                )
            })
        }),
        Story::new("composer-blocked", |_, window, cx| {
            build(window, cx, |c, window, cx| {
                c.set_availability(
                    Availability::Blocked {
                        user_id: "user-aiko".into(),
                    },
                    window,
                    cx,
                )
            })
        }),
        Story::new("composer-blocked-unblocking", |_, window, cx| {
            build(window, cx, |c, window, cx| {
                c.set_availability(
                    Availability::Blocked {
                        user_id: "user-aiko".into(),
                    },
                    window,
                    cx,
                );
                c.unblock(cx);
            })
        }),
        Story::new("composer-narrow", |_, window, cx| {
            build(window, cx, |c, window, cx| {
                c.insert_at_caret("hey @a", window, cx)
            })
        }),
        Story::new("composer-mention-rtl", |_, window, cx| {
            build(window, cx, |c, window, cx| {
                c.insert_at_caret("ask @lay", window, cx)
            })
        }),
        Story::new("composer-drop", |_, window, cx| {
            build(window, cx, |c, _, cx| c.set_dropping(true, cx))
        }),
        Story::new("composer-drop-unavailable", |_, window, cx| {
            build(window, cx, |c, window, cx| {
                c.set_availability(
                    Availability::Open {
                        can_attach: false,
                        channel_name: channel("announcements"),
                    },
                    window,
                    cx,
                );
                c.set_dropping(true, cx);
            })
        }),
        Story::new("composer-thread-drop", |_, window, cx| {
            host_mode(window, cx, ComposerMode::Thread, "Reply...", |c, _, cx| {
                c.set_dropping(true, cx)
            })
        }),
        Story::new("composer-spelling", |_, window, cx| {
            build(window, cx, |c, window, cx| spelled(c, SPELLING, window, cx))
        }),
        Story::new("composer-spelling-edit", |_, window, cx| {
            host_mode(
                window,
                cx,
                ComposerMode::Edit {
                    message_id: "m-4".into(),
                },
                "",
                |c, window, cx| {
                    fill_edit(c, false, window, cx);
                    spelled(c, " Sory, recieved it twice.", window, cx)
                },
            )
        }),
        Story::new("composer-ime-preedit", |_, window, cx| {
            build(window, cx, |c, window, cx| {
                c.compose_for_story("日本語", window, cx)
            })
        }),
    ]
}
