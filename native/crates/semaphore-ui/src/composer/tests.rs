//! Interaction tests: real keys, clicks and focus through `gpui_kit::test`, on the kit's real field.

use super::model::{
    Availability, ComposerEvent, ComposerMode, DraftStore, MentionSource, PendingAttachment,
    ReplyTarget,
};
use super::view::{Composer, ComposerConfig};
use gpui_kit::component::input::TextareaState;
use gpui_kit::test::{TestInput, TestQueryExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ClipboardEntry, ClipboardItem, Context, ElementId,
    ElementInputHandler, Entity, ExternalPaths, Image, ImageFormat, IntoElement, ParentElement,
    Point, Render, Role, Size, Styled, TestAppContext, Window, WindowBounds, WindowOptions, div,
    px, size,
};
use semaphore_core::model::{Conversation, MentionCandidate, MentionKind, MessageDraft};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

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
        [
            candidate(MentionKind::Special, "here", "Notify online", "@here"),
            candidate(MentionKind::Alias, "a1", "3 members", "@night-crew"),
            candidate(MentionKind::User, "u1", "Ava Chen", "@ava"),
            candidate(MentionKind::User, "u2", "Ben Okafor", "@ben"),
            candidate(MentionKind::Channel, "c1", "general", "#general"),
        ]
        .into_iter()
        .filter(|c| c.insert_text.contains(query))
        // A right-to-left name, offered only when asked for, so the other lists stay as they are.
        .chain(
            (query.len() >= 2 && "layla".starts_with(query))
                .then(|| candidate(MentionKind::User, "u3", "ليلى حداد", "@layla")),
        )
        .collect()
    }

    fn max_message_length(&self) -> u32 {
        4000
    }
}

struct Host {
    composer: Entity<Composer>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        crate::kit::BehaviourRoot::new(
            div()
                .size_full()
                .flex()
                .flex_col()
                .justify_end()
                .child(self.composer.clone())
                .child(crate::kit::ToastRegion::new()),
        )
    }
}

fn init(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(cx);
    });
}

#[derive(Default)]
struct Log {
    sends: Vec<(Conversation, MessageDraft, usize)>,
    typing: usize,
    emoji: usize,
    files: usize,
    edit_last: usize,
    timeout_ended: usize,
    edits: Vec<(String, MessageDraft, Option<Vec<String>>)>,
    cancels: Vec<String>,
    dictionary: Vec<String>,
    unblocks: Vec<String>,
}

struct Rig {
    window: AnyWindowHandle,
    composer: Entity<Composer>,
    drafts: Entity<DraftStore>,
    log: Rc<RefCell<Log>>,
}

fn channel(id: &str) -> Conversation {
    Conversation::Channel { id: id.into() }
}

fn rig(cx: &mut TestAppContext) -> Rig {
    rig_sized(cx, size(px(900.), px(800.)))
}

fn rig_sized(cx: &mut TestAppContext, window_size: Size<gpui_kit::Pixels>) -> Rig {
    init(cx);
    let drafts = cx.update(|cx| cx.new(|_| DraftStore::default()));
    open(cx, window_size, drafts)
}

fn open(
    cx: &mut TestAppContext,
    window_size: Size<gpui_kit::Pixels>,
    drafts: Entity<DraftStore>,
) -> Rig {
    open_mode(cx, window_size, drafts, ComposerMode::Send, None)
}

fn rig_mode(cx: &mut TestAppContext, mode: ComposerMode) -> Rig {
    init(cx);
    let drafts = cx.update(|cx| cx.new(|_| DraftStore::default()));
    open_mode(cx, size(px(900.), px(800.)), drafts, mode, None)
}

/// The composer an instance with its own upload limit builds (`ServerInfo::max_file_bytes`).
fn rig_with_limit(cx: &mut TestAppContext, max_file_bytes: Option<u64>) -> Rig {
    init(cx);
    let drafts = cx.update(|cx| cx.new(|_| DraftStore::default()));
    open_mode(
        cx,
        size(px(900.), px(800.)),
        drafts,
        ComposerMode::Send,
        max_file_bytes,
    )
}

fn open_mode(
    cx: &mut TestAppContext,
    window_size: Size<gpui_kit::Pixels>,
    drafts: Entity<DraftStore>,
    mode: ComposerMode,
    max_file_bytes: Option<u64>,
) -> Rig {
    let log = Rc::new(RefCell::new(Log::default()));
    let (window, composer) = cx.update(|cx| {
        let store = drafts.clone();
        let log = log.clone();
        let mut made = None;
        let handle = gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: window_size,
                })),
                ..Default::default()
            },
            cx,
            |window, cx| {
                let composer = cx.new(|cx| {
                    Composer::new(
                        ComposerConfig {
                            conversation: channel("a"),
                            source: Rc::new(Fixture),
                            drafts: store,
                            placeholder: "Type a message...".into(),
                            max_file_bytes,
                            attachment_type_caps: None,
                            mode,
                        },
                        window,
                        cx,
                    )
                });
                let log = log.clone();
                cx.subscribe(&composer, move |_, event: &ComposerEvent, _| {
                    let mut log = log.borrow_mut();
                    match event {
                        ComposerEvent::Send {
                            conversation,
                            draft,
                            attachments,
                        } => {
                            log.sends
                                .push((conversation.clone(), draft.clone(), attachments.len()))
                        }
                        ComposerEvent::Typing => log.typing += 1,
                        ComposerEvent::OpenEmojiPicker => log.emoji += 1,
                        ComposerEvent::OpenFilePicker => log.files += 1,
                        ComposerEvent::EditLastMessage => log.edit_last += 1,
                        ComposerEvent::TimeoutEnded => log.timeout_ended += 1,
                        ComposerEvent::SaveEdit {
                            message_id,
                            draft,
                            keep_attachment_ids,
                        } => log.edits.push((
                            message_id.clone(),
                            draft.clone(),
                            keep_attachment_ids.clone(),
                        )),
                        ComposerEvent::CancelEdit { message_id } => {
                            log.cancels.push(message_id.clone())
                        }
                        ComposerEvent::OpenGifs => {}
                        ComposerEvent::AddToDictionary { word } => {
                            log.dictionary.push(word.clone())
                        }
                        ComposerEvent::Unblock { user_id } => log.unblocks.push(user_id.clone()),
                    }
                })
                .detach();
                made = Some(composer.clone());
                cx.new(|_| Host { composer })
            },
        )
        .expect("window");
        (handle.0, made.expect("built"))
    });
    Rig {
        window,
        composer,
        drafts,
        log,
    }
}

impl Rig {
    /// Runs `f` with a frame drawn first, and settles deferred effects after.
    fn with<R>(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&Entity<Composer>, &mut Window, &mut App) -> R,
    ) -> R {
        let out = cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let out = f(&self.composer, window, cx);
                window.render_frame(cx);
                out
            })
            .expect("window");
        cx.run_until_parked();
        out
    }

    fn typed(&self, cx: &mut TestAppContext, text: &str) {
        self.with(cx, |_, window, cx| window.input(text, cx));
    }

    fn press(&self, cx: &mut TestAppContext, key: &str) {
        self.with(cx, |_, window, cx| window.press(key, cx));
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        self.with(cx, |_, window, cx| window.click(id, cx));
    }

    fn value(&self, cx: &mut TestAppContext) -> String {
        cx.update(|cx| self.composer.read(cx).value(cx).to_string())
    }

    fn field(&self, cx: &mut TestAppContext) -> Entity<TextareaState> {
        cx.update(|cx| self.composer.read(cx).field_state())
    }

    fn field_id(&self, cx: &mut TestAppContext) -> ElementId {
        let field = self.field(cx);
        ("input", field.entity_id()).into()
    }

    fn menu_open(&self, cx: &mut TestAppContext) -> bool {
        self.with(cx, |_, window, _| window.try_find("mention-list").is_some())
    }

    /// The `index`th option of the open mention list.
    fn option(&self, cx: &mut TestAppContext, index: usize) -> ElementId {
        self.with(cx, |_, window, _| {
            let options = window.find_all_by_role(Role::ListBoxOption);
            options[index].path().last().expect("an id").clone()
        })
    }

    fn options(&self, cx: &mut TestAppContext) -> Vec<(String, bool)> {
        self.with(cx, |_, window, _| {
            window
                .find_all_by_role(Role::ListBoxOption)
                .iter()
                .map(|option| {
                    // "Ava Chen, @ava" or "@here, Notify online": the inserted text.
                    let label = option.label().unwrap_or_default();
                    let handle = label
                        .split(", ")
                        .find(|part| part.starts_with(['@', '#']))
                        .unwrap_or(label);
                    (handle.to_owned(), option.selected().unwrap_or(false))
                })
                .collect()
        })
    }

    fn selected_option(&self, cx: &mut TestAppContext) -> Option<String> {
        self.options(cx)
            .into_iter()
            .find(|(_, s)| *s)
            .map(|(l, _)| l)
    }

    fn sends(&self) -> usize {
        self.log.borrow().sends.len()
    }

    fn last_draft(&self) -> MessageDraft {
        self.log.borrow().sends.last().expect("a send").1.clone()
    }

    fn settle(&self, cx: &mut TestAppContext, result: Result<(), String>) {
        self.with(cx, |composer, window, cx| {
            composer.update(cx, |composer, cx| composer.send_settled(result, window, cx));
        });
    }

    fn availability(&self, cx: &mut TestAppContext, availability: Availability) {
        self.with(cx, |composer, window, cx| {
            composer.update(cx, |composer, cx| {
                composer.set_availability(availability, window, cx)
            });
        });
    }

    /// Drives the text-input protocol an input method uses, on the field itself.
    fn ime<R>(&self, cx: &mut TestAppContext, f: impl FnOnce(&mut TestInput, &mut App) -> R) -> R {
        let field = self.field(cx);
        let id = self.field_id(cx);
        self.with(cx, |_, window, cx| {
            let bounds = window.find(id).bounds();
            let mut input = TestInput::new(ElementInputHandler::new(bounds, field), window);
            f(&mut input, cx)
        })
    }
}

/// A part of the kit composer (`field`, `submit`, `attach`, `banner-cancel`, `drop`, `hint-save`).
fn part(name: &'static str) -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new("composer".into()), name.into())
}

/// The danger toast's words, while one shows.
fn toast(rig: &Rig, cx: &mut TestAppContext) -> Option<String> {
    rig.with(cx, |_, window, _| {
        window
            .try_find("composer-error")
            .and_then(|toast| toast.label().map(str::to_owned))
    })
}

/// The error above the field of a thread reply or an inline edit, while one shows.
fn alert(rig: &Rig, cx: &mut TestAppContext) -> Option<String> {
    rig.with(cx, |_, window, _| {
        window
            .try_find("composer-error-alert")
            .and_then(|alert| alert.label().map(str::to_owned))
    })
}

/// A press does nothing and the control says why it can't act.
fn unavailable(rig: &Rig, cx: &mut TestAppContext, label: &str) -> bool {
    rig.with(cx, |_, window, _| {
        window.find_by_label(label).description() == Some("unavailable")
    })
}

fn file(name: &str) -> PendingAttachment {
    PendingAttachment::from_path(std::path::Path::new(name))
}

#[gpui_kit::test]
fn enter_sends_and_shift_enter_makes_a_new_line(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "first");
    rig.press(cx, "shift-enter");
    rig.typed(cx, "second");
    assert_eq!(rig.value(cx), "first\nsecond");
    assert_eq!(rig.sends(), 0);

    rig.press(cx, "enter");
    assert_eq!(rig.sends(), 1);
    assert_eq!(rig.last_draft().text, "first\nsecond");
    assert_eq!(rig.log.borrow().sends[0].0, channel("a"));
    assert_eq!(rig.value(cx), "", "the field clears at once");
    assert!(rig.log.borrow().typing > 0);
}

#[gpui_kit::test]
fn only_whitespace_does_not_send_and_outer_whitespace_is_trimmed(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.press(cx, "enter");
    rig.typed(cx, "   ");
    rig.press(cx, "enter");
    assert_eq!(rig.sends(), 0);
    rig.typed(cx, "hi ");
    rig.press(cx, "enter");
    assert_eq!(rig.last_draft().text, "hi");
}

#[gpui_kit::test]
fn the_send_button_sends_and_gives_focus_back(cx: &mut TestAppContext) {
    let rig = rig(cx);
    assert!(
        unavailable(&rig, cx, "Send message"),
        "unavailable while empty"
    );
    rig.typed(cx, "hi");
    assert!(!unavailable(&rig, cx, "Send message"));
    rig.click(cx, part("submit"));
    assert_eq!(rig.sends(), 1);
    let busy = rig.with(cx, |_, window, _| {
        window.find_by_label("Send message").description() == Some("busy")
    });
    assert!(busy, "busy while it is on its way");
    let id = rig.field_id(cx);
    assert_eq!(
        rig.with(cx, |_, window, _| window.find(id).focused()),
        Some(true)
    );
}

#[gpui_kit::test]
fn one_send_at_a_time_and_a_failure_puts_the_message_back(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "first");
    rig.press(cx, "enter");
    rig.typed(cx, "second");
    rig.press(cx, "enter");
    assert_eq!(rig.sends(), 1, "the second waits for the first to settle");
    assert_eq!(rig.value(cx), "second");

    rig.settle(cx, Ok(()));
    rig.press(cx, "enter");
    assert_eq!(rig.sends(), 2);
    assert_eq!(rig.value(cx), "");

    rig.settle(cx, Err(String::new()));
    assert_eq!(rig.value(cx), "second", "failed, so it comes back");
    assert_eq!(
        toast(&rig, cx).as_deref(),
        Some("Failed to send message. Please try again.")
    );
}

#[gpui_kit::test]
fn a_thread_reply_shows_a_failed_send_above_its_field_not_in_the_window(cx: &mut TestAppContext) {
    let rig = rig_mode(cx, ComposerMode::Thread);
    rig.typed(cx, "a reply");
    rig.press(cx, "enter");
    rig.settle(cx, Err(String::new()));
    assert_eq!(
        alert(&rig, cx).as_deref(),
        Some("Failed to send message. Please try again."),
        "where the reply goes, in the panel"
    );
    assert_eq!(rig.value(cx), "a reply", "and the reply comes back");
    assert_eq!(
        toast(&rig, cx),
        None,
        "no toast: it would float at the foot of the channel behind"
    );
    // Typing again takes the error away with it.
    rig.typed(cx, "x");
    assert_eq!(alert(&rig, cx), None);
}

#[gpui_kit::test]
fn a_failure_does_not_overwrite_what_was_typed_since(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "first");
    rig.press(cx, "enter");
    rig.typed(cx, "newer");
    rig.settle(cx, Err("nope".into()));
    assert_eq!(rig.value(cx), "newer");
}

#[gpui_kit::test]
fn the_field_grows_with_its_text_up_to_the_cap(cx: &mut TestAppContext) {
    // A wide window caps the draft at ten lines (`ComposerCap::Desktop`), a phone at four.
    let line = semaphore_design::lounge::TEXT_BODY.line_height;
    let rig = rig_sized(cx, size(px(900.), px(800.)));
    let id = rig.field_id(cx);
    let height = |rig: &Rig, cx: &mut TestAppContext| {
        let id = id.clone();
        rig.with(cx, |_, window, _| window.find(id).bounds().size.height)
    };
    let one = height(&rig, cx);
    assert_eq!(one, px(line));
    rig.typed(cx, "a");
    rig.press(cx, "shift-enter");
    rig.typed(cx, "b");
    assert_eq!(height(&rig, cx), px(line * 2.));
    for _ in 0..20 {
        rig.press(cx, "shift-enter");
    }
    assert_eq!(height(&rig, cx), px(line * 10.));

    let phone = rig_sized(cx, size(px(390.), px(800.)));
    let id = phone.field_id(cx);
    for _ in 0..20 {
        phone.press(cx, "shift-enter");
    }
    let tall = phone.with(cx, |_, window, _| window.find(id).bounds().size.height);
    assert_eq!(tall, px(line * 4.));
}

#[gpui_kit::test]
fn the_field_lines_up_with_send(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let (field, send) = rig.with(cx, |_, window, _| {
        (
            window.find(part("field")).bounds(),
            window.find(part("submit")).bounds(),
        )
    });
    assert_eq!(field.size.height, send.size.height);
    assert_eq!(field.bottom(), send.bottom());
}

#[gpui_kit::test]
fn each_conversation_keeps_its_draft(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let switch = |rig: &Rig, cx: &mut TestAppContext, id: &str| {
        let conversation = channel(id);
        rig.with(cx, |composer, window, cx| {
            composer.update(cx, |composer, cx| {
                composer.set_conversation(conversation, window, cx)
            });
        });
    };
    rig.typed(cx, "for a");
    rig.with(cx, |composer, window, cx| {
        composer.update(cx, |composer, cx| {
            composer.add_attachments(vec![file("a.txt")], window, cx)
        });
    });
    switch(&rig, cx, "b");
    assert_eq!(rig.value(cx), "");
    assert!(rig.with(cx, |_, window, _| {
        window.try_find_by_label("Remove a.txt").is_none()
    }));
    rig.typed(cx, "for b");
    switch(&rig, cx, "a");
    assert_eq!(rig.value(cx), "for a");
    assert!(rig.with(cx, |_, window, _| {
        window.try_find_by_label("Remove a.txt").is_some()
    }));
    // The caret comes back too.
    assert_eq!(rig.field(cx).read_with(cx, |f, _| f.cursor()), 5);
    switch(&rig, cx, "b");
    assert_eq!(rig.value(cx), "for b");
}

#[gpui_kit::test]
fn switching_does_not_count_as_typing_or_reopen_a_finished_send(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "x");
    let typed = rig.log.borrow().typing;
    rig.with(cx, |composer, window, cx| {
        composer.update(cx, |composer, cx| {
            composer.set_conversation(channel("b"), window, cx)
        });
    });
    assert_eq!(rig.log.borrow().typing, typed);
}

#[gpui_kit::test]
fn a_draft_outlives_the_composer(cx: &mut TestAppContext) {
    let first = rig(cx);
    first.typed(cx, "still here");
    let drafts = first.drafts.clone();
    let second = open(cx, size(px(900.), px(800.)), drafts);
    assert_eq!(second.value(cx), "still here");
    second.press(cx, "enter");
    assert!(cx.update(|cx| second.drafts.read(cx).get(&channel("a")).is_none()));
}

#[gpui_kit::test]
fn the_dropdown_lists_users_aliases_and_special_mentions_for_at(cx: &mut TestAppContext) {
    let rig = rig(cx);
    assert!(!rig.menu_open(cx));
    rig.typed(cx, "hi @");
    let labels: Vec<_> = rig
        .options(cx)
        .into_iter()
        .map(|(label, _)| label)
        .collect();
    assert_eq!(labels, ["@here", "@night-crew", "@ava", "@ben"]);
    rig.typed(cx, "av");
    let labels: Vec<_> = rig
        .options(cx)
        .into_iter()
        .map(|(label, _)| label)
        .collect();
    assert_eq!(labels, ["@ava"]);
    rig.typed(cx, "x");
    assert!(!rig.menu_open(cx), "nothing matches, so it closes");
}

#[gpui_kit::test]
fn hash_lists_channels(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "see #");
    assert_eq!(rig.selected_option(cx).as_deref(), Some("#general"));
    rig.press(cx, "tab");
    assert_eq!(rig.value(cx), "see #general ");
    rig.press(cx, "enter");
    let mention = rig.last_draft().mentions[0].clone();
    assert_eq!(
        (mention.start, mention.end, mention.kind),
        (4, 12, MentionKind::Channel)
    );
}

#[gpui_kit::test]
fn arrow_keys_move_and_wrap_while_the_field_stays_put(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "@");
    assert_eq!(rig.selected_option(cx).as_deref(), Some("@here"));
    rig.press(cx, "down");
    assert_eq!(rig.selected_option(cx).as_deref(), Some("@night-crew"));
    rig.press(cx, "up");
    rig.press(cx, "up");
    assert_eq!(
        rig.selected_option(cx).as_deref(),
        Some("@ben"),
        "wraps to the end"
    );
    rig.press(cx, "down");
    assert_eq!(
        rig.selected_option(cx).as_deref(),
        Some("@here"),
        "wraps to the start"
    );
    assert_eq!(rig.value(cx), "@");
    let id = rig.field_id(cx);
    assert_eq!(
        rig.with(cx, |_, window, _| window.find(id).focused()),
        Some(true)
    );
}

#[gpui_kit::test]
fn enter_and_tab_pick_rather_than_send(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "hello @a");
    rig.press(cx, "down");
    rig.press(cx, "enter");
    assert_eq!(rig.sends(), 0);
    assert_eq!(rig.value(cx), "hello @ava ");
    assert!(!rig.menu_open(cx));
    assert_eq!(rig.field(cx).read_with(cx, |f, _| f.cursor()), 11);

    rig.typed(cx, "and @b");
    rig.press(cx, "tab");
    assert_eq!(rig.value(cx), "hello @ava and @ben ");

    rig.press(cx, "enter");
    let draft = rig.last_draft();
    assert_eq!(draft.text, "hello @ava and @ben");
    let got: Vec<_> = draft
        .mentions
        .iter()
        .map(|m| (m.start, m.end, m.id.as_str()))
        .collect();
    assert_eq!(got, [(6, 10, "u1"), (15, 19, "u2")]);
}

#[gpui_kit::test]
fn undo_takes_a_picked_mention_back(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "@b");
    rig.press(cx, "enter");
    assert_eq!(rig.value(cx), "@ben ");
    rig.press(cx, "ctrl-z");
    assert_eq!(rig.value(cx), "@b");
}

#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn ctrl_shift_z_and_ctrl_y_redo(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "@b");
    rig.press(cx, "enter");
    for redo in ["ctrl-shift-z", "ctrl-y"] {
        rig.press(cx, "ctrl-z");
        assert_eq!(rig.value(cx), "@b");
        rig.press(cx, redo);
        assert_eq!(rig.value(cx), "@ben ", "{redo}");
    }
}

#[gpui_kit::test]
fn a_click_on_a_row_picks_it_and_the_field_keeps_focus(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "@");
    let second = rig.option(cx, 1);
    rig.click(cx, second);
    assert_eq!(rig.value(cx), "@night-crew ");
    let id = rig.field_id(cx);
    assert_eq!(
        rig.with(cx, |_, window, _| window.find(id).focused()),
        Some(true)
    );
}

#[gpui_kit::test]
fn the_list_sits_over_the_conversation_above_the_composer(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "@");
    let (list, field) = rig.with(cx, |_, window, _| {
        (
            window.find("mention-list").bounds(),
            window.find(part("field")).bounds(),
        )
    });
    assert!(list.bottom() <= field.top(), "{list:?} above {field:?}");
    assert!(list.size.width >= field.size.width, "across the composer");
    rig.press(cx, "up");
    assert_eq!(rig.selected_option(cx).as_deref(), Some("@ben"));
}

#[gpui_kit::test]
fn escape_closes_it_until_the_text_changes(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "@a");
    assert!(rig.menu_open(cx));
    rig.press(cx, "escape");
    assert!(!rig.menu_open(cx));
    assert_eq!(rig.value(cx), "@a");
    rig.typed(cx, "v");
    assert!(rig.menu_open(cx));
}

#[gpui_kit::test]
fn moving_the_caret_out_of_the_mention_closes_it(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "x @a");
    assert!(rig.menu_open(cx));
    rig.press(cx, "home");
    assert!(!rig.menu_open(cx));
    rig.press(cx, "end");
    assert!(rig.menu_open(cx));
}

#[gpui_kit::test]
fn a_phone_has_the_same_buttons_and_no_actions_sheet(cx: &mut TestAppContext) {
    let rig = rig_sized(cx, size(px(360.), px(700.)));
    for label in ["Add emoji", "Attach a file", "Send message"] {
        let role = rig.with(cx, |_, window, _| window.find_by_label(label).role());
        assert_eq!(role, Some(Role::Button), "{label}");
    }
    assert!(rig.with(cx, |_, window, _| {
        window.try_find("composer-actions").is_none()
    }));
    rig.click(cx, "composer-emoji");
    assert_eq!(rig.log.borrow().emoji, 1);
}

#[gpui_kit::test]
fn ctrl_b_and_i_wrap_and_unwrap_the_selection(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "hello");
    rig.press(cx, "ctrl-a");
    rig.press(cx, "ctrl-b");
    assert_eq!(rig.value(cx), "**hello**");
    assert_eq!(rig.field(cx).read_with(cx, |f, _| f.selected_range()), 2..7);
    rig.press(cx, "ctrl-b");
    assert_eq!(rig.value(cx), "hello");
    rig.press(cx, "ctrl-i");
    assert_eq!(rig.value(cx), "_hello_");
    rig.press(cx, "ctrl-z");
    assert_eq!(rig.value(cx), "hello", "formatting is undoable");
}

#[gpui_kit::test]
fn ctrl_b_with_no_selection_puts_the_caret_between_the_markers(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "x ");
    rig.press(cx, "ctrl-b");
    rig.typed(cx, "y");
    assert_eq!(rig.value(cx), "x **y**");
}

#[gpui_kit::test]
fn the_emoji_button_asks_the_owner_and_the_answer_lands_at_the_caret(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "ab");
    rig.press(cx, "left");
    rig.click(cx, "composer-emoji");
    assert_eq!(rig.log.borrow().emoji, 1);
    rig.with(cx, |composer, window, cx| {
        composer.update(cx, |composer, cx| {
            composer.set_emoji_picker_open(false, cx);
            composer.insert_at_caret("🙂", window, cx);
        });
    });
    assert_eq!(rig.value(cx), "a🙂b");
    let id = rig.field_id(cx);
    assert_eq!(
        rig.with(cx, |_, window, _| window.find(id).focused()),
        Some(true)
    );
}

#[gpui_kit::test]
fn attachments_list_remove_and_go_with_the_message(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.click(cx, part("attach"));
    assert_eq!(rig.log.borrow().files, 1);
    rig.with(cx, |composer, window, cx| {
        composer.update(cx, |composer, cx| {
            composer.add_attachments(vec![file("a.txt"), file("b.txt")], window, cx)
        });
    });
    let remove = ElementId::NamedChild(
        std::sync::Arc::new(ElementId::NamedInteger("composer-file".into(), 0)),
        "remove".into(),
    );
    rig.click(cx, remove);
    assert!(rig.with(cx, |_, window, _| {
        window.try_find_by_label("Remove a.txt").is_none()
    }));
    assert!(rig.with(cx, |_, window, _| {
        window.try_find_by_label("Remove b.txt").is_some()
    }));

    // Files alone are enough to send.
    rig.press(cx, "enter");
    assert_eq!(rig.log.borrow().sends[0].2, 1);
    assert!(rig.with(cx, |_, window, _| {
        window.try_find_by_label("Remove b.txt").is_none()
    }));
}

#[gpui_kit::test]
fn attachment_limits_match_the_web(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let add = |rig: &Rig, cx: &mut TestAppContext, files: Vec<PendingAttachment>| {
        rig.with(cx, |composer, window, cx| {
            composer.update(cx, |c, cx| c.add_attachments(files, window, cx))
        });
    };
    add(
        &rig,
        cx,
        (0..11).map(|i| file(&format!("{i}.txt"))).collect(),
    );
    assert_eq!(
        toast(&rig, cx).as_deref(),
        Some("Maximum 10 files per message")
    );
    assert!(
        rig.with(cx, |_, window, _| window
            .try_find_by_label("Remove 0.txt")
            .is_none()),
        "all or none"
    );

    let big = PendingAttachment {
        size_bytes: Some(11 * 1024 * 1024),
        ..file("big.bin")
    };
    add(&rig, cx, vec![big]);
    let copy = "File \"big.bin\" exceeds the 10 MB size limit";
    assert_eq!(toast(&rig, cx).as_deref(), Some(copy));
}

/// Adds [files] to [rig], as the file dialog or a drop does.
fn add_files(rig: &Rig, cx: &mut TestAppContext, files: Vec<PendingAttachment>) {
    rig.with(cx, |composer, window, cx| {
        composer.update(cx, |c, cx| c.add_attachments(files, window, cx))
    });
}

fn sized(name: &str, bytes: u64) -> PendingAttachment {
    PendingAttachment {
        size_bytes: Some(bytes),
        ..file(name)
    }
}

/// The instance's limit is the composer's: a server that takes 25 MB accepts a 20 MB file.
#[gpui_kit::test]
fn a_servers_upload_limit_replaces_the_web_fallback(cx: &mut TestAppContext) {
    let rig = rig_with_limit(cx, Some(25 * 1024 * 1024));
    add_files(&rig, cx, vec![sized("video.mov", 20 * 1024 * 1024)]);
    assert_eq!(toast(&rig, cx), None);
    assert!(rig.with(cx, |_, window, _| {
        window.try_find_by_label("Remove video.mov").is_some()
    }));
}

/// A server that takes 5 MB refuses 8 MB, and says the limit it used.
#[gpui_kit::test]
fn a_server_that_takes_5_megabytes_refuses_an_8_megabyte_file(cx: &mut TestAppContext) {
    let rig = rig_with_limit(cx, Some(5 * 1024 * 1024));
    add_files(&rig, cx, vec![sized("big.bin", 8 * 1024 * 1024)]);
    assert_eq!(
        toast(&rig, cx).as_deref(),
        Some("File \"big.bin\" exceeds the 5 MB size limit")
    );
    assert!(rig.with(cx, |_, window, _| {
        window.try_find_by_label("Remove big.bin").is_none()
    }));
}

/// A server that sends no limit leaves the web's 10 MB in force.
#[gpui_kit::test]
fn no_server_limit_keeps_the_webs_10_megabytes(cx: &mut TestAppContext) {
    let rig = rig_with_limit(cx, None);
    add_files(&rig, cx, vec![sized("big.bin", 11 * 1024 * 1024)]);
    assert_eq!(
        toast(&rig, cx).as_deref(),
        Some("File \"big.bin\" exceeds the 10 MB size limit")
    );
}

/// The server's per-type caps sit under its limit: 40 MB of video goes, of picture doesn't.
#[gpui_kit::test]
fn a_file_is_checked_against_its_types_cap(cx: &mut TestAppContext) {
    const MB: u64 = 1024 * 1024;
    let rig = rig_with_limit(cx, Some(500 * MB));
    rig.with(cx, |composer, _, cx| {
        composer.update(cx, |c, _| {
            c.attachment_type_caps = Some(semaphore_core::model::AttachmentTypeCaps {
                image_bytes: 25 * MB,
                video_bytes: 500 * MB,
                audio_bytes: 50 * MB,
                document_bytes: 100 * MB,
            })
        })
    });
    add_files(&rig, cx, vec![sized("clip.mp4", 40 * MB)]);
    assert_eq!(toast(&rig, cx), None);
    add_files(&rig, cx, vec![sized("photo.PNG", 40 * MB)]);
    assert_eq!(
        toast(&rig, cx).as_deref(),
        Some("File \"photo.PNG\" exceeds the 25 MB size limit")
    );
}

/// A current server sends its one limit for every type: a picture goes up to it too.
#[gpui_kit::test]
fn one_limit_holds_for_every_type(cx: &mut TestAppContext) {
    const MB: u64 = 1024 * 1024;
    let rig = rig_with_limit(cx, Some(1024 * MB));
    rig.with(cx, |composer, _, cx| {
        composer.update(cx, |c, _| {
            c.attachment_type_caps = Some(semaphore_core::model::AttachmentTypeCaps {
                image_bytes: 1024 * MB,
                video_bytes: 1024 * MB,
                audio_bytes: 1024 * MB,
                document_bytes: 1024 * MB,
            })
        })
    });
    add_files(&rig, cx, vec![sized("photo.png", 1024 * MB)]);
    assert_eq!(toast(&rig, cx), None);
    add_files(&rig, cx, vec![sized("big.png", 1024 * MB + 1)]);
    assert_eq!(
        toast(&rig, cx).as_deref(),
        Some("File \"big.png\" exceeds the 1 GB size limit")
    );
}

#[gpui_kit::test]
fn attaching_can_be_turned_off(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.availability(
        cx,
        Availability::Open {
            can_attach: false,
            channel_name: Some("general".into()),
        },
    );
    assert!(unavailable(&rig, cx, "Attach a file"));
    rig.click(cx, part("attach"));
    assert_eq!(
        rig.log.borrow().files,
        0,
        "an unavailable button opens nothing"
    );
    rig.with(cx, |composer, window, cx| {
        composer.update(cx, |composer, cx| {
            composer.add_attachments(vec![file("a.txt")], window, cx)
        });
    });
    let copy = "Attaching files is turned off in #general";
    assert_eq!(toast(&rig, cx).as_deref(), Some(copy));
    assert!(rig.with(cx, |_, window, _| {
        window.try_find_by_label("Remove a.txt").is_none()
    }));
}

#[gpui_kit::test]
fn a_channel_where_nothing_can_be_written_takes_no_files_and_says_nothing(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.availability(
        cx,
        Availability::ReadOnly {
            channel_name: Some("general".into()),
            posting_roles: vec!["Member".into()],
        },
    );
    rig.with(cx, |composer, window, cx| {
        composer.update(cx, |composer, cx| {
            composer.add_attachments(vec![file("a.txt")], window, cx)
        });
    });
    assert!(
        rig.with(cx, |_, window, _| window
            .try_find_by_label("Remove a.txt")
            .is_none()),
        "no file queued where a message can never go"
    );
    assert_eq!(
        toast(&rig, cx),
        None,
        "and nothing said about attaching: the notice above says why"
    );
}

#[gpui_kit::test]
fn pasting_text_inserts_it(cx: &mut TestAppContext) {
    let rig = rig(cx);
    cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("line one\nline two".into())));
    rig.press(cx, "ctrl-v");
    assert_eq!(rig.value(cx), "line one\nline two", "keeps its newlines");
}

#[gpui_kit::test]
fn pasting_an_image_adds_it_and_inserts_nothing(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "look");
    let image = Image::from_bytes(ImageFormat::Png, vec![1, 2, 3]);
    cx.update(|cx| {
        cx.write_to_clipboard(ClipboardItem {
            entries: vec![ClipboardEntry::Image(image)],
        })
    });
    rig.press(cx, "ctrl-v");
    assert_eq!(rig.value(cx), "look");
    assert!(rig.with(cx, |_, window, _| {
        window.try_find_by_label("Remove image.png").is_some()
    }));
}

#[gpui_kit::test]
fn pasting_files_alone_inserts_no_paths(cx: &mut TestAppContext) {
    let rig = rig(cx);
    cx.update(|cx| {
        cx.write_to_clipboard(ClipboardItem {
            entries: vec![ClipboardEntry::ExternalPaths(ExternalPaths(
                vec![std::path::PathBuf::from("/tmp/a.png")].into(),
            ))],
        })
    });
    rig.press(cx, "ctrl-v");
    assert_eq!(rig.value(cx), "", "not even the path");
    assert!(
        rig.with(cx, |_, window, _| {
            window.try_find_by_label("Remove a.png").is_some()
        }),
        "the file itself is queued"
    );
}

#[gpui_kit::test]
fn a_reply_shows_goes_with_the_message_and_escape_cancels_it(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let set_reply = |rig: &Rig, cx: &mut TestAppContext| {
        rig.with(cx, |composer, window, cx| {
            composer.update(cx, |composer, cx| {
                composer.set_reply(
                    Some(ReplyTarget {
                        message_id: "m1".into(),
                        author_name: "Priya".into(),
                        snippet: "two\nlines".into(),
                    }),
                    window,
                    cx,
                )
            });
        });
    };
    set_reply(&rig, cx);
    assert!(rig.with(cx, |_, window, _| {
        window.try_find_by_label("Cancel reply").is_some()
    }));

    rig.press(cx, "escape");
    assert!(rig.with(cx, |_, window, _| {
        window.try_find_by_label("Cancel reply").is_none()
    }));

    set_reply(&rig, cx);
    rig.click(cx, part("banner-cancel"));
    assert!(rig.with(cx, |_, window, _| {
        window.try_find_by_label("Cancel reply").is_none()
    }));

    set_reply(&rig, cx);
    rig.typed(cx, "answer");
    rig.press(cx, "enter");
    assert_eq!(rig.last_draft().reply_to_message_id.as_deref(), Some("m1"));
    assert!(rig.with(cx, |_, window, _| {
        window.try_find_by_label("Cancel reply").is_none()
    }));
}

#[gpui_kit::test]
fn escape_closes_the_dropdown_before_it_cancels_a_reply(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.with(cx, |composer, window, cx| {
        composer.update(cx, |composer, cx| {
            composer.set_reply(
                Some(ReplyTarget {
                    message_id: "m1".into(),
                    author_name: "Priya".into(),
                    snippet: "s".into(),
                }),
                window,
                cx,
            )
        });
    });
    rig.typed(cx, "@");
    rig.press(cx, "escape");
    assert!(!rig.menu_open(cx));
    assert!(rig.with(cx, |_, window, _| {
        window.try_find_by_label("Cancel reply").is_some()
    }));
}

#[gpui_kit::test]
fn up_in_an_empty_composer_asks_to_edit_the_last_message(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.press(cx, "up");
    assert_eq!(rig.log.borrow().edit_last, 1);
    rig.typed(cx, "x");
    rig.press(cx, "up");
    assert_eq!(rig.log.borrow().edit_last, 1);
}

/// The owner's slow-mode line, set by the test.
fn wait_source(
    rig: &Rig,
    cx: &mut TestAppContext,
) -> std::rc::Rc<std::cell::RefCell<Option<String>>> {
    let line = std::rc::Rc::new(std::cell::RefCell::new(None));
    let read = line.clone();
    rig.with(cx, |composer, window, cx| {
        composer.update(cx, |c, cx| {
            c.set_slowmode_wait(std::rc::Rc::new(move || read.borrow().clone()), window, cx)
        })
    });
    line
}

#[gpui_kit::test]
fn slow_mode_holds_the_send_but_not_the_typing(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let wait = wait_source(&rig, cx);
    rig.typed(cx, "one");
    rig.press(cx, "enter");
    *wait.borrow_mut() = Some("wait 30 s".into());
    rig.settle(cx, Ok(()));
    assert_eq!(rig.sends(), 1);

    let status = |rig: &Rig, cx: &mut TestAppContext| {
        rig.with(cx, |_, window, _| {
            window
                .try_find("composer-slowmode")
                .map(|status| status.label().unwrap_or_default().to_owned())
        })
    };
    assert_eq!(status(&rig, cx).as_deref(), Some("wait 30 s"));

    rig.typed(cx, "two");
    assert_eq!(rig.value(cx), "two");
    rig.press(cx, "enter");
    assert_eq!(rig.sends(), 1, "held");
    assert_eq!(rig.value(cx), "two", "and not lost");
    assert!(unavailable(&rig, cx, "Send message"));

    // The line is asked for again each second.
    *wait.borrow_mut() = Some("wait 18 s".into());
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(status(&rig, cx).as_deref(), Some("wait 18 s"));

    *wait.borrow_mut() = None;
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(status(&rig, cx), None);
    rig.press(cx, "enter");
    assert_eq!(rig.sends(), 2);
}

#[gpui_kit::test]
fn a_gif_held_by_slow_mode_says_so_in_a_toast(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let wait = wait_source(&rig, cx);
    let hold = |rig: &Rig, cx: &mut TestAppContext| {
        rig.with(cx, |composer, window, cx| {
            composer.update(cx, |c, cx| c.hold_gif(window, cx))
        })
    };
    assert!(!hold(&rig, cx));
    *wait.borrow_mut() = Some("wait 30 s".into());
    assert!(hold(&rig, cx));
    cx.run_until_parked();
    let toast = rig.with(cx, |_, window, _| {
        window
            .try_find("composer-held")
            .and_then(|toast| toast.label().map(str::to_owned))
    });
    assert_eq!(toast.as_deref(), Some("wait 30 s"));
}

#[gpui_kit::test]
fn a_denied_user_gets_a_notice_and_no_field(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "kept");
    let id = rig.field_id(cx);
    let cases = [
        (
            Availability::NoPermission {
                channel_name: Some("general".into()),
            },
            "You can't send messages in #general",
        ),
        (
            Availability::NoPermission { channel_name: None },
            "You can't send messages in this channel",
        ),
        (
            Availability::ReadOnly {
                channel_name: Some("news".into()),
                posting_roles: vec!["Moderator".into(), "Admin".into()],
            },
            "#news is read-only. Only Moderator and Admin can post.",
        ),
        (
            Availability::ReadOnly {
                channel_name: None,
                posting_roles: vec![],
            },
            "This channel is read-only.",
        ),
        (
            Availability::Banned { reason: None },
            "You're banned from this community",
        ),
        (
            Availability::TimedOut {
                until: None,
                reason: Some("spam".into()),
            },
            "You're timed out in this community. Reason: spam",
        ),
    ];
    for (availability, copy) in cases {
        rig.availability(cx, availability);
        let (role, label, field) = rig.with(cx, |_, window, _| {
            let notice = window.find(part("notice"));
            (
                notice.role(),
                notice.label().map(str::to_owned),
                window.try_find(id.clone()),
            )
        });
        assert_eq!(role, Some(Role::Status));
        assert_eq!(label.as_deref(), Some(copy));
        assert!(field.is_none(), "{copy}");
    }
    rig.press(cx, "enter");
    assert_eq!(rig.sends(), 0);

    rig.availability(cx, Availability::default());
    assert_eq!(rig.value(cx), "kept", "the draft waits");
    assert_eq!(
        rig.with(cx, |_, window, _| window.find(id).focused()),
        Some(true)
    );
}

fn blocked() -> Availability {
    Availability::Blocked {
        user_id: "user-aiko".into(),
    }
}

fn unblocking(rig: &Rig, cx: &mut TestAppContext) -> bool {
    rig.with(cx, |composer, _, cx| composer.read(cx).is_unblocking())
}

#[gpui_kit::test]
fn a_blocked_dm_shows_a_notice_with_unblock(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "kept");
    let id = rig.field_id(cx);
    rig.availability(cx, blocked());
    let (label, field, button) = rig.with(cx, |_, window, _| {
        let notice = window.find(part("notice"));
        let button = window.find(part("notice-action"));
        (
            notice.label().map(str::to_owned),
            window.try_find(id.clone()),
            (button.role(), button.label().map(str::to_owned)),
        )
    });
    assert_eq!(
        label.as_deref(),
        Some("You can't send messages to a user you blocked.")
    );
    assert!(field.is_none());
    assert_eq!(button, (Some(Role::Button), Some("Unblock".to_owned())));
    rig.press(cx, "enter");
    assert_eq!(rig.sends(), 0);

    // Unblock asks the owner once; the button is busy until it answers.
    rig.click(cx, part("notice-action"));
    assert_eq!(rig.log.borrow().unblocks, ["user-aiko"]);
    assert!(unblocking(&rig, cx));
    rig.click(cx, part("notice-action"));
    assert_eq!(
        rig.log.borrow().unblocks.len(),
        1,
        "a busy Unblock ignores presses"
    );

    // The block list changed: the field is back with the draft, and focused.
    rig.with(cx, |composer, window, cx| {
        composer.update(cx, |composer, cx| {
            composer.unblock_settled("user-aiko", Ok(()), window, cx)
        })
    });
    rig.availability(cx, Availability::default());
    assert!(!unblocking(&rig, cx));
    assert_eq!(rig.value(cx), "kept", "the draft waits");
    assert_eq!(
        rig.with(cx, |_, window, _| window.find(id).focused()),
        Some(true)
    );
}

#[gpui_kit::test]
fn a_failed_unblock_says_so_and_can_be_tried_again(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.availability(cx, blocked());
    rig.click(cx, part("notice-action"));
    rig.with(cx, |composer, window, cx| {
        composer.update(cx, |composer, cx| {
            composer.unblock_settled("user-aiko", Err("boom".into()), window, cx)
        })
    });
    assert!(!unblocking(&rig, cx));
    assert_eq!(
        rig.with(cx, |composer, _, cx| composer
            .read(cx)
            .error()
            .map(|error| error.to_string())),
        Some("Couldn't unblock. Try again.".to_owned())
    );
    rig.click(cx, part("notice-action"));
    assert_eq!(rig.log.borrow().unblocks.len(), 2);
}

#[gpui_kit::test]
fn unblock_is_in_the_tab_order(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.availability(cx, blocked());
    // The notice's button is the only stop the composer has left: the next stop is Unblock.
    rig.with(cx, |_, window, cx| window.focus_next(cx));
    assert_eq!(
        rig.with(cx, |_, window, _| window
            .find(part("notice-action"))
            .focused()),
        Some(true)
    );
}

#[gpui_kit::test]
fn a_block_landing_cancels_a_reply(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.with(cx, |composer, window, cx| {
        composer.update(cx, |composer, cx| {
            composer.set_reply(
                Some(ReplyTarget {
                    message_id: "m1".into(),
                    author_name: "Aiko".into(),
                    snippet: "hi".into(),
                }),
                window,
                cx,
            )
        });
    });
    rig.availability(cx, blocked());
    rig.availability(cx, Availability::default());
    assert!(rig.with(cx, |_, window, _| {
        window.try_find_by_label("Cancel reply").is_none()
    }));
    rig.typed(cx, "after");
    rig.press(cx, "enter");
    assert_eq!(rig.last_draft().reply_to_message_id, None);
}

#[gpui_kit::test]
fn a_timeout_counts_down_and_opens_by_itself(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let until = cx.update(|cx| cx.background_executor().now()) + Duration::from_secs(90);
    rig.availability(
        cx,
        Availability::TimedOut {
            until: Some(until),
            reason: None,
        },
    );
    let label = |rig: &Rig, cx: &mut TestAppContext| {
        rig.with(cx, |_, window, _| {
            window
                .try_find(part("notice"))
                .map(|n| n.label().unwrap_or_default().to_owned())
        })
    };
    assert_eq!(label(&rig, cx).as_deref(), Some("Timed out, 2 min left"));
    cx.executor().advance_clock(Duration::from_secs(50));
    cx.run_until_parked();
    assert_eq!(label(&rig, cx).as_deref(), Some("Timed out, 40 s left"));
    cx.executor().advance_clock(Duration::from_secs(41));
    cx.run_until_parked();
    assert_eq!(label(&rig, cx), None);
    assert_eq!(rig.log.borrow().timeout_ended, 1);
    rig.typed(cx, "back");
    rig.press(cx, "enter");
    assert_eq!(rig.sends(), 1);
}

#[gpui_kit::test]
fn composition_shows_a_preedit_and_commits(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "abc");

    let marked = rig.ime(cx, |input, cx| {
        input.compose_text(None, "にほん", Some(3..3), cx);
        input.marked_text_range(cx)
    });
    assert_eq!(marked, Some(3..6), "UTF-16 range of the preedit");
    assert_eq!(rig.value(cx), "abcにほん", "the preedit shows in the field");

    let marked = rig.ime(cx, |input, cx| {
        input.compose_text(None, "日本", Some(2..2), cx);
        input.marked_text_range(cx)
    });
    assert_eq!(marked, Some(3..5));
    assert_eq!(
        rig.value(cx),
        "abc日本",
        "the next preedit replaces the last"
    );

    let marked = rig.ime(cx, |input, cx| {
        input.commit_text("日本語", cx);
        input.marked_text_range(cx)
    });
    assert_eq!(marked, None);
    assert_eq!(rig.value(cx), "abc日本語");

    rig.press(cx, "enter");
    assert_eq!(rig.last_draft().text, "abc日本語");
}

#[gpui_kit::test]
fn cancelling_a_composition_leaves_the_text_as_it_was(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "abc");
    rig.ime(cx, |input, cx| {
        input.compose_text(None, "に", Some(1..1), cx);
        input.compose_text(None, "", None, cx);
    });
    assert_eq!(rig.value(cx), "abc");
    rig.press(cx, "enter");
    assert_eq!(rig.last_draft().text, "abc");
}

#[gpui_kit::test]
fn candidates_are_placed_at_the_caret(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "hello ");
    let field = rig.field(cx);
    let id = rig.field_id(cx);
    let (caret, candidate_at) = rig.with(cx, |_, window, cx| {
        let bounds = window.find(id).bounds();
        let mut handler = ElementInputHandler::new(bounds, field.clone());
        use gpui_kit::InputHandler as _;
        handler.replace_and_mark_text_in_range(None, "に", Some(1..1), window, cx);
        window.render_frame(cx);
        let caret = field.read(cx).cursor_layout().expect("laid out").0;
        (
            caret,
            handler
                .bounds_for_range(6..7, window, cx)
                .expect("IME bounds"),
        )
    });
    assert!(
        candidate_at.left() < caret.right() + px(1.),
        "{candidate_at:?} at {caret:?}"
    );
    assert!(
        (candidate_at.top() - caret.top()).abs() < px(8.),
        "{candidate_at:?} at {caret:?}"
    );
}

#[gpui_kit::test]
fn enter_during_composition_does_not_send(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "abc");
    rig.ime(cx, |input, cx| {
        input.compose_text(None, "に", Some(1..1), cx)
    });
    rig.press(cx, "enter");
    assert_eq!(
        rig.sends(),
        0,
        "an IME that lets Enter through is confirming"
    );
    assert_eq!(rig.value(cx), "abcに");
}

#[gpui_kit::test]
fn a_latin_preedit_does_not_open_the_dropdown(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "@");
    assert!(rig.menu_open(cx));
    // Pinyin: an input method composing latin letters, which would otherwise match `\w`.
    rig.ime(cx, |input, cx| {
        input.compose_text(None, "ben", Some(3..3), cx)
    });
    assert!(!rig.menu_open(cx), "open only over committed text");
    rig.ime(cx, |input, cx| input.commit_text("ben", cx));
    assert!(rig.menu_open(cx));
    assert_eq!(rig.selected_option(cx).as_deref(), Some("@ben"));
}

#[gpui_kit::test]
fn the_field_is_named_and_reports_its_value(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "hi");
    let id = rig.field_id(cx);
    let (role, label, value, placeholder, focused) = rig.with(cx, |_, window, _| {
        let field = window.find(id);
        (
            field.role(),
            field.label().map(str::to_owned),
            field.value().map(str::to_owned),
            field.placeholder().map(str::to_owned),
            field.focused(),
        )
    });
    assert_eq!(role, Some(Role::MultilineTextInput));
    // The kit names the field by what it is for, and draws that as its placeholder.
    assert_eq!(label.as_deref(), Some("Type a message..."));
    assert_eq!(value.as_deref(), Some("hi"));
    assert_eq!(placeholder, None);
    assert_eq!(focused, Some(true));
}

#[gpui_kit::test]
fn the_placeholder_follows_the_conversation(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let id = rig.field_id(cx);
    rig.with(cx, |composer, window, cx| {
        composer.update(cx, |composer, cx| {
            composer.set_placeholder("Message #random", window, cx)
        })
    });
    let label = rig.with(cx, |_, window, _| {
        window.find(id).label().map(str::to_owned)
    });
    assert_eq!(label.as_deref(), Some("Message #random"));
    let placeholder = cx.update(|cx| rig.composer.read(cx).placeholder().to_string());
    assert_eq!(placeholder, "Message #random");
}

#[gpui_kit::test]
fn every_control_is_named_with_the_webs_label(cx: &mut TestAppContext) {
    let rig = rig(cx);
    for label in ["Add emoji", "Attach a file", "Send message"] {
        let role = rig.with(cx, |_, window, _| window.find_by_label(label).role());
        assert_eq!(role, Some(Role::Button), "{label}");
    }
    rig.typed(cx, "@");
    let listbox = rig.with(cx, |_, window, _| {
        window.find_by_label("Mention suggestions").role()
    });
    assert_eq!(listbox, Some(Role::ListBox));
    assert_eq!(rig.options(cx).len(), 4);
}

// Offsets: the field, `rules` and `DraftMention` all count bytes, and the input protocol counts
// UTF-16 units, so these use text where the three differ: CJK is 3 bytes and 1 unit, an emoji 4 and 2.

#[gpui_kit::test]
fn a_mention_after_non_ascii_text_lands_and_its_range_slices_cleanly(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "日本🙂 @b");
    assert_eq!(rig.selected_option(cx).as_deref(), Some("@ben"));
    rig.press(cx, "enter");
    assert_eq!(rig.value(cx), "日本🙂 @ben ");
    let caret = rig.field(cx).read_with(cx, |f, _| f.cursor());
    assert_eq!(caret, "日本🙂 @ben ".len());

    rig.typed(cx, "語");
    rig.press(cx, "enter");
    let draft = rig.last_draft();
    assert_eq!(draft.text, "日本🙂 @ben 語");
    let mention = &draft.mentions[0];
    assert_eq!(
        &draft.text[mention.start as usize..mention.end as usize],
        "@ben"
    );
}

#[gpui_kit::test]
fn a_mention_with_non_ascii_text_on_both_sides_replaces_only_the_query(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "日本 @b");
    rig.typed(cx, " 語🙂");
    for _ in 0..3 {
        rig.press(cx, "left");
    }
    assert!(rig.menu_open(cx), "the caret is back at the end of @b");
    rig.press(cx, "tab");
    assert_eq!(rig.value(cx), "日本 @ben  語🙂");
    assert_eq!(
        rig.field(cx).read_with(cx, |f, _| f.cursor()),
        "日本 @ben ".len()
    );
}

#[gpui_kit::test]
fn formatting_keeps_a_non_ascii_selection_whole(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "日本🙂");
    rig.press(cx, "ctrl-a");
    rig.press(cx, "ctrl-b");
    assert_eq!(rig.value(cx), "**日本🙂**");
    let selection = rig.field(cx).read_with(cx, |f, _| f.selected_range());
    assert_eq!(selection, 2..2 + "日本🙂".len());
    assert_eq!(
        rig.field(cx)
            .read_with(cx, |f, _| f.selected_value().to_string()),
        "日本🙂"
    );
    rig.press(cx, "ctrl-b");
    assert_eq!(rig.value(cx), "日本🙂");
}

#[gpui_kit::test]
fn a_draft_restores_its_caret_inside_non_ascii_text(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "日本🙂語");
    rig.press(cx, "left");
    let switch = |rig: &Rig, cx: &mut TestAppContext, id: &str| {
        let conversation = channel(id);
        rig.with(cx, |composer, window, cx| {
            composer.update(cx, |composer, cx| {
                composer.set_conversation(conversation, window, cx)
            });
        });
    };
    switch(&rig, cx, "b");
    switch(&rig, cx, "a");
    assert_eq!(
        rig.field(cx).read_with(cx, |f, _| f.cursor()),
        "日本🙂".len()
    );
    rig.typed(cx, "x");
    assert_eq!(rig.value(cx), "日本🙂x語");
}

#[gpui_kit::test]
fn composition_after_an_emoji_counts_utf16_and_the_field_counts_bytes(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "日🙂");
    let marked = rig.ime(cx, |input, cx| {
        input.compose_text(None, "に", Some(1..1), cx);
        input.marked_text_range(cx)
    });
    // 日 is one unit and 🙂 two, so the preedit starts at 3 in UTF-16, and at 7 in bytes.
    assert_eq!(marked, Some(3..4));
    rig.ime(cx, |input, cx| input.commit_text("語", cx));
    assert_eq!(rig.value(cx), "日🙂語");
    assert_eq!(
        rig.field(cx).read_with(cx, |f, _| f.cursor()),
        "日🙂語".len()
    );

    // A mention straight after committed composition still opens: `@` starts its own token.
    rig.typed(cx, " @b");
    assert!(rig.menu_open(cx));
    rig.press(cx, "enter");
    assert_eq!(rig.value(cx), "日🙂語 @ben ");
}

#[gpui_kit::test]
fn a_leading_space_is_trimmed_before_ranges_are_taken(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "  日本 @ben");
    rig.press(cx, "escape");
    rig.press(cx, "enter");
    let draft = rig.last_draft();
    assert_eq!(draft.text, "日本 @ben");
    let mention = &draft.mentions[0];
    assert_eq!(
        &draft.text[mention.start as usize..mention.end as usize],
        "@ben"
    );
}

// ---- Edit and thread modes (W1). ----

fn edit_mode() -> ComposerMode {
    ComposerMode::Edit {
        message_id: "m-1".into(),
    }
}

fn attachment(id: &str, name: &str) -> semaphore_core::model::AttachmentView {
    semaphore_core::model::AttachmentView {
        file_id: id.into(),
        filename: name.into(),
        mime_type: "application/octet-stream".into(),
        size_bytes: 1,
        kind: semaphore_core::model::AttachmentKind::Other,
        has_thumbnail: false,
        width: None,
        height: None,
    }
}

fn start_edit(
    rig: &Rig,
    cx: &mut TestAppContext,
    draft: MessageDraft,
    files: Vec<semaphore_core::model::AttachmentView>,
) {
    rig.with(cx, |composer, window, cx| {
        composer.update(cx, |composer, cx| {
            composer.set_edit_content(draft, files, window, cx)
        })
    });
}

#[gpui_kit::test]
fn edit_mode_saves_on_enter_keeping_mentions(cx: &mut TestAppContext) {
    let rig = rig_mode(cx, edit_mode());
    let draft = MessageDraft {
        text: "hi @ava".into(),
        mentions: vec![semaphore_core::model::DraftMention {
            start: 3,
            end: 7,
            kind: MentionKind::User,
            id: "u1".into(),
        }],
        ..MessageDraft::default()
    };
    start_edit(&rig, cx, draft, Vec::new());
    assert_eq!(rig.value(cx), "hi @ava");
    rig.typed(cx, " again");
    rig.press(cx, "enter");
    let log = rig.log.borrow();
    assert!(log.sends.is_empty(), "an edit never sends a new message");
    let (id, draft, keep) = &log.edits[0];
    assert_eq!(id, "m-1");
    assert_eq!(draft.text, "hi @ava again");
    assert_eq!(draft.mentions.len(), 1);
    assert_eq!(draft.mentions[0].id, "u1");
    assert_eq!(
        *keep, None,
        "untouched attachments stay as the server has them"
    );
}

#[gpui_kit::test]
fn edit_mode_escape_cancels_and_keeps_no_draft(cx: &mut TestAppContext) {
    let rig = rig_mode(cx, edit_mode());
    start_edit(
        &rig,
        cx,
        MessageDraft {
            text: "old".into(),
            ..MessageDraft::default()
        },
        Vec::new(),
    );
    rig.typed(cx, " new");
    rig.press(cx, "escape");
    assert_eq!(rig.log.borrow().cancels, vec!["m-1".to_owned()]);
    assert!(rig.log.borrow().edits.is_empty());
    let saved = cx.update(|cx| rig.drafts.read(cx).get(&channel("a")).is_some());
    assert!(!saved, "the edit's text isn't the conversation's draft");
}

#[gpui_kit::test]
fn edit_mode_removing_an_attachment_lists_the_rest(cx: &mut TestAppContext) {
    let rig = rig_mode(cx, edit_mode());
    start_edit(
        &rig,
        cx,
        MessageDraft {
            text: "files".into(),
            ..MessageDraft::default()
        },
        vec![attachment("f1", "a.png"), attachment("f2", "b.pdf")],
    );
    rig.click(
        cx,
        ElementId::NamedChild(
            std::sync::Arc::new(ElementId::NamedInteger("composer-kept".into(), 0)),
            "remove".into(),
        ),
    );
    rig.click(cx, part("hint-save"));
    let log = rig.log.borrow();
    assert_eq!(log.edits[0].2, Some(vec!["f2".to_owned()]));
}

#[gpui_kit::test]
fn edit_mode_wont_save_an_empty_message(cx: &mut TestAppContext) {
    let rig = rig_mode(cx, edit_mode());
    start_edit(
        &rig,
        cx,
        MessageDraft {
            text: "x".into(),
            ..MessageDraft::default()
        },
        Vec::new(),
    );
    rig.press(cx, "backspace");
    rig.press(cx, "enter");
    assert!(rig.log.borrow().edits.is_empty());
}

#[gpui_kit::test]
fn thread_mode_has_no_attach_or_edit_last(cx: &mut TestAppContext) {
    let rig = rig_mode(cx, ComposerMode::Thread);
    let has_attach = rig.with(cx, |_, window, _| window.try_find(part("attach")).is_some());
    assert!(!has_attach);
    rig.press(cx, "up");
    assert_eq!(rig.log.borrow().edit_last, 0);
    rig.typed(cx, "a reply");
    rig.press(cx, "enter");
    assert_eq!(rig.log.borrow().sends.len(), 1);
}

#[gpui_kit::test]
fn pasting_files_with_text_adds_the_files_and_inserts_the_text(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let image = Image::from_bytes(ImageFormat::Png, vec![1, 2, 3]);
    cx.update(|cx| {
        cx.write_to_clipboard(ClipboardItem {
            entries: vec![
                ClipboardEntry::Image(image),
                ClipboardEntry::String(gpui_kit::ClipboardString::new("caption".into())),
            ],
        })
    });
    rig.press(cx, "ctrl-v");
    assert_eq!(rig.value(cx), "caption");
    assert!(rig.with(cx, |_, window, _| {
        window.try_find_by_label("Remove image.png").is_some()
    }));
}

#[gpui_kit::test]
fn pasting_a_file_where_attaching_is_off_says_why(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.availability(
        cx,
        Availability::Open {
            can_attach: false,
            channel_name: Some("news".into()),
        },
    );
    let image = Image::from_bytes(ImageFormat::Png, vec![1, 2, 3]);
    cx.update(|cx| {
        cx.write_to_clipboard(ClipboardItem {
            entries: vec![ClipboardEntry::Image(image)],
        })
    });
    rig.press(cx, "ctrl-v");
    assert_eq!(
        toast(&rig, cx).as_deref(),
        Some("Attaching files is turned off in #news")
    );
    assert!(rig.with(cx, |_, window, _| {
        window.try_find_by_label("Remove image.png").is_none()
    }));
}

#[gpui_kit::test]
fn pasting_an_image_into_a_thread_reply_says_where_files_can_go(cx: &mut TestAppContext) {
    let rig = rig_mode(cx, ComposerMode::Thread);
    let image = Image::from_bytes(ImageFormat::Png, vec![1, 2, 3]);
    cx.update(|cx| {
        cx.write_to_clipboard(ClipboardItem {
            entries: vec![ClipboardEntry::Image(image)],
        })
    });
    rig.press(cx, "ctrl-v");
    // A thread reply has no attach button, so this is the only way to hear why its files go
    // nowhere: above the field, since the panel is away from the window's toast.
    assert_eq!(
        alert(&rig, cx).as_deref(),
        Some("Files can't be attached to a thread reply")
    );
    assert_eq!(rig.value(cx), "", "no path text in the reply");
    assert!(
        rig.with(cx, |_, window, _| {
            window.try_find_by_label("Remove image.png").is_none()
        }),
        "and nothing queued"
    );
}

#[gpui_kit::test]
fn ctrl_b_during_composition_belongs_to_the_input_method(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "ab");
    rig.ime(cx, |input, cx| {
        input.compose_text(None, "に", Some(1..1), cx)
    });
    rig.press(cx, "ctrl-b");
    assert_eq!(rig.value(cx), "abに", "no markers around a preedit");
}

fn drop_label(rig: &Rig, cx: &mut TestAppContext) -> Option<String> {
    rig.with(cx, |_, window, _| {
        window
            .try_find(part("drop"))
            .and_then(|drop| drop.label().map(str::to_owned))
    })
}

fn set_dropping(rig: &Rig, cx: &mut TestAppContext, dropping: bool) {
    rig.with(cx, |composer, _, cx| {
        composer.update(cx, |composer, cx| composer.set_dropping(dropping, cx))
    });
}

#[gpui_kit::test]
fn files_over_the_conversation_draw_the_composer_as_the_drop_target(cx: &mut TestAppContext) {
    let rig = rig(cx);
    assert_eq!(drop_label(&rig, cx), None);
    set_dropping(&rig, cx, true);
    assert_eq!(
        drop_label(&rig, cx).as_deref(),
        Some("Drop files to attach them")
    );
    set_dropping(&rig, cx, false);
    assert_eq!(drop_label(&rig, cx), None);

    rig.availability(
        cx,
        Availability::Open {
            can_attach: false,
            channel_name: Some("general".into()),
        },
    );
    set_dropping(&rig, cx, true);
    assert_eq!(
        drop_label(&rig, cx).as_deref(),
        Some("Attaching files is turned off in #general"),
        "says why they can't go"
    );
}

#[gpui_kit::test]
fn a_thread_reply_takes_no_files_and_says_so(cx: &mut TestAppContext) {
    let rig = rig_mode(cx, ComposerMode::Thread);
    set_dropping(&rig, cx, true);
    assert_eq!(
        drop_label(&rig, cx).as_deref(),
        Some("Files can't be attached to a thread reply")
    );
    set_dropping(&rig, cx, false);
    // The real way in: a thread reply has no attach button, so a picture pasted into it is what
    // tells the reader where files can go.
    let image = Image::from_bytes(ImageFormat::Png, vec![1, 2, 3]);
    cx.update(|cx| {
        cx.write_to_clipboard(ClipboardItem {
            entries: vec![ClipboardEntry::Image(image)],
        })
    });
    rig.press(cx, "ctrl-v");
    assert_eq!(
        alert(&rig, cx).as_deref(),
        Some("Files can't be attached to a thread reply")
    );
    assert_eq!(toast(&rig, cx), None, "not in the channel's toast");
}

#[gpui_kit::test]
fn a_thread_composer_drop_zone_clears_after_a_lost_drag(cx: &mut TestAppContext) {
    let rig = rig_mode(cx, ComposerMode::Thread);
    let inside = rig.with(cx, |_, window, _| {
        window.find(part("field")).bounds().center()
    });
    let mut vcx = gpui_kit::VisualTestContext::from_window(rig.window, cx);
    vcx.simulate_event(gpui_kit::FileDropEvent::Entered {
        position: inside,
        paths: gpui_kit::ExternalPaths(vec![std::path::PathBuf::from("/tmp/a.png")].into()),
    });
    vcx.simulate_event(gpui_kit::FileDropEvent::Pending { position: inside });
    vcx.run_until_parked();
    assert_eq!(
        drop_label(&rig, cx).as_deref(),
        Some("Files can't be attached to a thread reply")
    );
    let mut vcx = gpui_kit::VisualTestContext::from_window(rig.window, cx);
    vcx.simulate_event(gpui_kit::MouseMoveEvent {
        position: inside,
        pressed_button: None,
        modifiers: gpui_kit::Modifiers::default(),
    });
    vcx.run_until_parked();
    assert_eq!(drop_label(&rig, cx), None);
}

#[gpui_kit::test]
fn an_edit_in_place_has_the_hint_and_its_buttons_save_and_cancel(cx: &mut TestAppContext) {
    let rig = rig_mode(cx, edit_mode());
    start_edit(
        &rig,
        cx,
        MessageDraft {
            text: "draft".into(),
            ..MessageDraft::default()
        },
        Vec::new(),
    );
    assert!(rig.with(cx, |_, window, _| window.try_find(part("submit")).is_none()));
    rig.click(cx, part("hint-cancel"));
    assert_eq!(rig.log.borrow().cancels, vec!["m-1".to_owned()]);
    rig.click(cx, part("hint-save"));
    assert_eq!(rig.log.borrow().edits.len(), 1);
}

// ---- An edit waits for the server (a failed edit keeps the text). ----

impl Rig {
    fn edit_settled(&self, cx: &mut TestAppContext, result: Result<(), String>) -> bool {
        self.with(cx, |composer, window, cx| {
            composer.update(cx, |composer, cx| composer.edit_settled(result, window, cx))
        })
    }
}

fn start_text_edit(rig: &Rig, cx: &mut TestAppContext, text: &str) {
    start_edit(
        rig,
        cx,
        MessageDraft {
            text: text.into(),
            ..MessageDraft::default()
        },
        Vec::new(),
    );
}

#[gpui_kit::test]
fn a_saved_edit_closes_when_the_server_accepts_it(cx: &mut TestAppContext) {
    let rig = rig_mode(cx, edit_mode());
    start_text_edit(&rig, cx, "old");
    rig.typed(cx, " new");
    rig.press(cx, "enter");
    assert_eq!(rig.log.borrow().edits.len(), 1);
    assert!(rig.edit_settled(cx, Ok(())), "the owner may close it");
    assert_eq!(alert(&rig, cx), None);
}

#[gpui_kit::test]
fn a_failed_edit_keeps_the_text_and_says_why(cx: &mut TestAppContext) {
    let rig = rig_mode(cx, edit_mode());
    start_edit(
        &rig,
        cx,
        MessageDraft {
            text: "hi @ava".into(),
            mentions: vec![semaphore_core::model::DraftMention {
                start: 3,
                end: 7,
                kind: MentionKind::User,
                id: "u1".into(),
            }],
            ..MessageDraft::default()
        },
        vec![attachment("f1", "a.png"), attachment("f2", "b.png")],
    );
    rig.click(
        cx,
        ElementId::NamedChild(
            std::sync::Arc::new(ElementId::NamedInteger("composer-kept".into(), 0)),
            "remove".into(),
        ),
    );
    rig.typed(cx, " again");
    rig.press(cx, "enter");
    assert!(!rig.edit_settled(cx, Err("You can't edit that.".into())));
    assert_eq!(rig.value(cx), "hi @ava again", "the text stays");
    assert_eq!(alert(&rig, cx).as_deref(), Some("You can't edit that."));
    // Save again retries, with the same mention and the same removed file.
    rig.press(cx, "enter");
    let log = rig.log.borrow();
    assert_eq!(log.edits.len(), 2);
    assert_eq!(log.edits[1].1.text, "hi @ava again");
    assert_eq!(log.edits[1].1.mentions[0].id, "u1");
    assert_eq!(log.edits[1].2, Some(vec!["f2".to_owned()]));
}

#[gpui_kit::test]
fn a_failed_edit_with_no_reason_gives_a_plain_one(cx: &mut TestAppContext) {
    let rig = rig_mode(cx, edit_mode());
    start_text_edit(&rig, cx, "old");
    rig.press(cx, "enter");
    rig.edit_settled(cx, Err(String::new()));
    assert_eq!(
        alert(&rig, cx).as_deref(),
        Some("Failed to save the edit. Please try again.")
    );
}

#[gpui_kit::test]
fn a_second_enter_while_saving_sends_the_edit_once(cx: &mut TestAppContext) {
    let rig = rig_mode(cx, edit_mode());
    start_text_edit(&rig, cx, "old");
    rig.press(cx, "enter");
    rig.press(cx, "enter");
    rig.click(cx, part("hint-save"));
    assert_eq!(rig.log.borrow().edits.len(), 1);
    // Once it is answered, Save works again.
    rig.edit_settled(cx, Err("no".into()));
    rig.press(cx, "enter");
    assert_eq!(rig.log.borrow().edits.len(), 2);
}

#[gpui_kit::test]
fn text_typed_after_save_keeps_the_editor_open(cx: &mut TestAppContext) {
    let rig = rig_mode(cx, edit_mode());
    start_text_edit(&rig, cx, "old");
    rig.press(cx, "enter");
    rig.typed(cx, " more");
    assert!(!rig.edit_settled(cx, Ok(())), "the new words aren't saved");
    assert_eq!(rig.value(cx), "old more");
}

#[gpui_kit::test]
fn removing_a_kept_file_after_save_keeps_the_editor_open(cx: &mut TestAppContext) {
    let rig = rig_mode(cx, edit_mode());
    start_edit(
        &rig,
        cx,
        MessageDraft {
            text: "files".into(),
            ..MessageDraft::default()
        },
        vec![attachment("f1", "a.png"), attachment("f2", "b.pdf")],
    );
    rig.press(cx, "enter");
    assert_eq!(rig.log.borrow().edits.len(), 1);
    rig.click(
        cx,
        ElementId::NamedChild(
            std::sync::Arc::new(ElementId::NamedInteger("composer-kept".into(), 0)),
            "remove".into(),
        ),
    );
    assert!(
        !rig.edit_settled(cx, Ok(())),
        "the removed file wasn't saved"
    );
    assert_eq!(rig.value(cx), "files");
    // The file stays removed, and Save sends the edit again with the remaining file.
    rig.click(cx, part("hint-save"));
    let log = rig.log.borrow();
    assert_eq!(log.edits.len(), 2);
    assert_eq!(log.edits[0].2, None);
    assert_eq!(log.edits[1].2, Some(vec!["f2".to_owned()]));
}

#[gpui_kit::test]
fn escape_while_saving_still_cancels(cx: &mut TestAppContext) {
    let rig = rig_mode(cx, edit_mode());
    start_text_edit(&rig, cx, "old");
    rig.press(cx, "enter");
    rig.press(cx, "escape");
    assert_eq!(rig.log.borrow().cancels, vec!["m-1".to_owned()]);
}

// ---- A thread box that may not post (the owner's availability, thread mode). ----

#[gpui_kit::test]
fn a_thread_box_shows_the_notice_and_keeps_its_text(cx: &mut TestAppContext) {
    let rig = rig_mode(cx, ComposerMode::Thread);
    rig.typed(cx, "half a reply");
    rig.availability(
        cx,
        Availability::NoPermission {
            channel_name: Some("general".into()),
        },
    );
    let label = rig.with(cx, |_, window, _| {
        window.find(part("notice")).label().map(str::to_owned)
    });
    assert_eq!(
        label.as_deref(),
        Some("You can't send messages in #general")
    );
    rig.availability(
        cx,
        Availability::Open {
            can_attach: false,
            channel_name: None,
        },
    );
    assert_eq!(rig.value(cx), "half a reply");
}

#[gpui_kit::test]
fn up_does_not_edit_with_files_queued(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.with(cx, |composer, window, cx| {
        composer.update(cx, |composer, cx| {
            composer.add_attachments(vec![file("a.txt")], window, cx)
        });
    });
    rig.press(cx, "up");
    assert_eq!(rig.log.borrow().edit_last, 0);
}

#[gpui_kit::test]
fn a_right_to_left_name_is_offered_and_picked(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "@lay");
    assert_eq!(rig.selected_option(cx).as_deref(), Some("@layla"));
    let name = rig.with(cx, |_, window, _| {
        window.find_all_by_role(Role::ListBoxOption)[0]
            .label()
            .map(str::to_owned)
    });
    assert_eq!(name.as_deref(), Some("ليلى حداد, @layla"));
    rig.press(cx, "enter");
    assert_eq!(rig.value(cx), "@layla ");
}

// ---- Spellcheck. ----

fn spelling_on(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::spell::Spelling::configure_now(true, vec![crate::spell::SpellLanguage::EnUs], cx)
    });
}

impl Rig {
    /// The marked words, as text.
    fn marked(&self, cx: &mut TestAppContext) -> Vec<String> {
        cx.update(|cx| {
            let composer = self.composer.read(cx);
            let text = composer.value(cx).to_string();
            composer
                .misspelled_ranges(cx)
                .into_iter()
                .map(|range| text[range].to_owned())
                .collect()
        })
    }

    /// Lets typing pause long enough for the check to run.
    fn pause(&self, cx: &mut TestAppContext) {
        cx.executor().advance_clock(super::spell::SPELL_DELAY);
        cx.run_until_parked();
    }

    /// Puts the caret at `offset`, as a right-click does, and builds the menu.
    fn right_click_at(
        &self,
        cx: &mut TestAppContext,
        offset: usize,
    ) -> Option<super::spell::MenuTarget> {
        let field = self.field(cx);
        cx.update(|cx| field.update(cx, |field, cx| field.set_selected_range(offset..offset, cx)));
        cx.update(|cx| {
            self.composer.update(cx, |composer, cx| {
                composer.spelling_menu(gpui_kit::component::native_menu::NativeMenu::new(), cx);
                composer.menu_target().cloned()
            })
        })
    }

    fn act(&self, cx: &mut TestAppContext, action: impl gpui_kit::Action) {
        let field = self.field_id(cx);
        self.with(cx, |_, window, cx| {
            window.click(field, cx);
            window.dispatch_action(Box::new(action), cx);
        });
    }
}

#[gpui_kit::test]
fn misspelled_words_are_marked_after_a_pause(cx: &mut TestAppContext) {
    let rig = rig(cx);
    spelling_on(cx);
    rig.typed(cx, "this is a mispeled wrod in `cdoe` for @ava ");
    assert!(rig.marked(cx).is_empty(), "nothing before the pause");
    rig.pause(cx);
    assert_eq!(rig.marked(cx), ["mispeled", "wrod"]);
}

#[gpui_kit::test]
fn the_word_being_typed_waits_and_an_edit_drops_its_mark(cx: &mut TestAppContext) {
    let rig = rig(cx);
    spelling_on(cx);
    rig.typed(cx, "hello wrld");
    rig.pause(cx);
    assert!(rig.marked(cx).is_empty(), "still typing it");
    rig.typed(cx, " ");
    rig.pause(cx);
    assert_eq!(rig.marked(cx), ["wrld"]);
    // Fixing the word drops the mark at once, before any check.
    let field = rig.field(cx);
    cx.update(|cx| field.update(cx, |field, cx| field.set_selected_range(7..7, cx)));
    rig.typed(cx, "o");
    assert!(rig.marked(cx).is_empty());
    rig.pause(cx);
    assert!(rig.marked(cx).is_empty(), "{:?}", rig.value(cx));
}

#[gpui_kit::test]
fn spelling_off_marks_nothing(cx: &mut TestAppContext) {
    let rig = rig(cx);
    spelling_on(cx);
    rig.typed(cx, "wrod ");
    rig.pause(cx);
    assert_eq!(rig.marked(cx), ["wrod"]);
    cx.update(|cx| crate::spell::Spelling::configure(false, vec![], cx));
    cx.run_until_parked();
    assert!(rig.marked(cx).is_empty());
}

#[gpui_kit::test]
fn a_suggestion_replaces_the_word(cx: &mut TestAppContext) {
    let rig = rig(cx);
    spelling_on(cx);
    rig.typed(cx, "one wrod here");
    rig.pause(cx);
    let target = rig.right_click_at(cx, 5).expect("on a marked word");
    assert_eq!(target.word, "wrod");
    let first = target.suggestions.first().cloned().expect("suggestions");
    rig.act(cx, super::spell::UseSuggestion0);
    assert_eq!(rig.value(cx), format!("one {first} here"));
    // Undo takes it back.
    rig.press(cx, "ctrl-z");
    assert_eq!(rig.value(cx), "one wrod here");
}

#[gpui_kit::test]
fn a_suggestion_leaves_the_other_marks_in_place(cx: &mut TestAppContext) {
    let rig = rig(cx);
    spelling_on(cx);
    rig.typed(cx, "teh wrod is definately here");
    rig.pause(cx);
    assert_eq!(rig.marked(cx), ["teh", "wrod", "definately"]);
    rig.right_click_at(cx, 5).expect("on a marked word");
    rig.act(cx, super::spell::UseSuggestion0);
    // At once, before any check: the others kept their marks, moved with the edit.
    let value = rig.value(cx);
    assert!(!value.contains("wrod"), "{value}");
    assert_eq!(rig.marked(cx), ["teh", "definately"]);
    rig.press(cx, "ctrl-z");
    assert_eq!(rig.value(cx), "teh wrod is definately here");
}

#[gpui_kit::test]
fn a_mark_moves_with_an_edit_before_it(cx: &mut TestAppContext) {
    let rig = rig(cx);
    spelling_on(cx);
    rig.typed(cx, "one wrod ");
    rig.pause(cx);
    assert_eq!(rig.marked(cx), ["wrod"]);
    let field = rig.field(cx);
    cx.update(|cx| field.update(cx, |field, cx| field.set_selected_range(0..0, cx)));
    rig.typed(cx, "and ");
    // Before any check: the mark slid along with the text after the edit.
    assert_eq!(rig.marked(cx), ["wrod"]);
    let ranges = cx.update(|cx| rig.composer.read(cx).misspelled_ranges(cx));
    assert_eq!(ranges, vec![8..12]);
}

#[gpui_kit::test]
fn words_go_to_the_dictionary_with_a_plain_apostrophe_and_no_possessive(cx: &mut TestAppContext) {
    let rig = rig(cx);
    spelling_on(cx);
    rig.typed(cx, "y\u{2019}allz and dropbearz's ");
    rig.pause(cx);
    rig.right_click_at(cx, 1).expect("marked");
    rig.act(cx, super::spell::AddToDictionary);
    let at = rig.value(cx).find("dropbearz").unwrap() + 2;
    rig.right_click_at(cx, at).expect("marked");
    rig.act(cx, super::spell::AddToDictionary);
    assert_eq!(rig.log.borrow().dictionary, ["y'allz", "dropbearz"]);
    // Once the owner has them, later messages accept every form.
    cx.update(|cx| {
        crate::spell::Spelling::set_personal_words(["y'allz".into(), "dropbearz".into()], cx)
    });
    rig.press(cx, "enter");
    rig.typed(cx, "y\u{2019}allz dropbearz dropbearz's ");
    rig.pause(cx);
    assert!(rig.marked(cx).is_empty());
    cx.update(|cx| crate::spell::Spelling::set_personal_words(Vec::<String>::new(), cx));
}

#[gpui_kit::test]
fn add_to_dictionary_and_ignore(cx: &mut TestAppContext) {
    let rig = rig(cx);
    spelling_on(cx);
    rig.typed(cx, "dropbearz and tomatilloz ");
    rig.pause(cx);
    assert_eq!(rig.marked(cx), ["dropbearz", "tomatilloz"]);
    rig.right_click_at(cx, 2).expect("marked");
    rig.act(cx, super::spell::AddToDictionary);
    assert_eq!(rig.log.borrow().dictionary, ["dropbearz"]);
    assert_eq!(rig.marked(cx), ["tomatilloz"]);
    rig.right_click_at(cx, 16).expect("marked");
    rig.act(cx, super::spell::IgnoreSpelling);
    assert!(rig.marked(cx).is_empty());
    rig.pause(cx);
    assert!(rig.marked(cx).is_empty(), "ignored for this message");
    // A sent message starts over.
    rig.press(cx, "enter");
    rig.typed(cx, "tomatilloz ");
    rig.pause(cx);
    assert_eq!(rig.marked(cx), ["tomatilloz"]);
}

#[gpui_kit::test]
fn the_menu_outside_a_marked_word_is_the_plain_one(cx: &mut TestAppContext) {
    let rig = rig(cx);
    spelling_on(cx);
    rig.typed(cx, "fine wrod ");
    rig.pause(cx);
    assert!(rig.right_click_at(cx, 1).is_none());
    assert_eq!(
        super::spell::menu_rows(None, false),
        [
            super::spell::MenuRow::Cut { disabled: true },
            super::spell::MenuRow::Copy { disabled: true },
            super::spell::MenuRow::Paste,
            super::spell::MenuRow::Separator,
            super::spell::MenuRow::SelectAll,
        ]
    );
    let target = rig.right_click_at(cx, 7).expect("marked");
    let rows = super::spell::menu_rows(Some(&target), false);
    assert!(matches!(rows[0], super::spell::MenuRow::Suggestion(0, _)));
    assert!(rows.contains(&super::spell::MenuRow::AddToDictionary));
    assert!(rows.contains(&super::spell::MenuRow::Ignore));
    assert_eq!(rows.last(), Some(&super::spell::MenuRow::Paste));
}

#[gpui_kit::test]
fn the_counter_shows_in_the_last_tenth_and_over_the_limit_nothing_sends(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let shown = |rig: &Rig, cx: &mut TestAppContext, label: &'static str| {
        rig.with(cx, move |_, window, _| {
            window.try_find_by_label(label).is_some()
        })
    };
    rig.typed(cx, &"a".repeat(3599));
    assert!(!shown(&rig, cx, "401 characters left"), "no counter yet");
    rig.typed(cx, "a");
    assert!(shown(&rig, cx, "400 characters left"));
    rig.typed(cx, &"a".repeat(401));
    assert!(shown(&rig, cx, "1 character over the limit"));
    rig.press(cx, "enter");
    assert_eq!(rig.sends(), 0, "over the limit nothing is sent");
    rig.press(cx, "backspace");
    rig.press(cx, "enter");
    assert_eq!(rig.sends(), 1, "at the limit it goes");
    assert_eq!(rig.last_draft().text.chars().count(), 4000);
}

#[gpui_kit::test]
fn an_unblock_answer_for_another_dm_does_not_touch_this_one(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let blocked_b = || Availability::Blocked {
        user_id: "user-bo".into(),
    };
    rig.availability(cx, blocked());
    rig.click(cx, part("notice-action"));
    assert!(unblocking(&rig, cx));

    // Switch to the blocked DM with B before A answers: B is not busy.
    rig.with(cx, |composer, window, cx| {
        composer.update(cx, |composer, cx| {
            composer.set_conversation(channel("b"), window, cx)
        })
    });
    rig.availability(cx, blocked_b());
    assert!(!unblocking(&rig, cx));

    // A's answers, success or failure, leave B alone.
    for result in [Ok(()), Err("boom".to_owned())] {
        rig.with(cx, |composer, window, cx| {
            composer.update(cx, |composer, cx| {
                composer.unblock_settled("user-aiko", result, window, cx)
            })
        });
        assert!(!unblocking(&rig, cx));
        assert!(rig.with(cx, |composer, _, cx| composer.read(cx).error().is_none()));
    }

    // B's own Unblock still works.
    rig.click(cx, part("notice-action"));
    assert_eq!(rig.log.borrow().unblocks, ["user-aiko", "user-bo"]);
    assert!(unblocking(&rig, cx));
}

// ---- Picture previews (3a). ----

mod previews {
    use super::*;
    use gpui_kit::RenderImage;
    use std::future::poll_fn;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::task::{Poll, Waker};

    /// One decode the test finishes by hand.
    #[derive(Default)]
    struct Slot {
        done: Option<Option<Arc<RenderImage>>>,
        waker: Option<Waker>,
    }

    type Started = (String, Arc<Mutex<Slot>>);

    /// A stand-in for `thumbnail` that waits until the test says each file is done.
    #[derive(Clone, Default)]
    struct Gate {
        slots: Rc<RefCell<Vec<Started>>>,
    }

    impl Gate {
        fn loader(&self) -> super::super::view::PreviewLoader {
            let slots = self.slots.clone();
            Rc::new(move |source, _, _, cx| {
                let super::super::model::AttachmentSource::Path(path) = source else {
                    panic!("only paths here");
                };
                let slot = Arc::new(Mutex::new(Slot::default()));
                let name = path.to_string_lossy().into_owned();
                slots.borrow_mut().push((name, slot.clone()));
                cx.background_spawn(poll_fn(move |task| {
                    let mut slot = slot.lock().unwrap();
                    match slot.done.take() {
                        Some(done) => Poll::Ready(done),
                        None => {
                            slot.waker = Some(task.waker().clone());
                            Poll::Pending
                        }
                    }
                }))
            })
        }

        fn started(&self) -> usize {
            self.slots.borrow().len()
        }

        fn slot(&self, name: &str) -> Arc<Mutex<Slot>> {
            self.slots
                .borrow()
                .iter()
                .rev()
                .find(|(n, _)| n == name)
                .unwrap_or_else(|| panic!("no decode started for {name}"))
                .1
                .clone()
        }

        /// The decode of `name` still has a task waiting on it (it was not cancelled).
        fn waiting(&self, name: &str) -> bool {
            Arc::strong_count(&self.slot(name)) > 2
        }

        fn finish(&self, name: &str, width: Option<u32>) {
            let slot = self.slot(name);
            let mut slot = slot.lock().unwrap();
            slot.done = Some(width.map(|width| {
                let frame = image::Frame::new(image::RgbaImage::new(width, 1));
                Arc::new(RenderImage::new(vec![frame]))
            }));
            if let Some(waker) = slot.waker.take() {
                waker.wake();
            }
        }
    }

    fn gated(cx: &mut TestAppContext) -> (Rig, Gate) {
        let rig = rig_with_limit(cx, Some(100 * 1024 * 1024));
        let gate = Gate::default();
        let loader = gate.loader();
        rig.with(cx, |composer, _, cx| {
            composer.update(cx, |c, _| c.set_preview_loader(loader))
        });
        (rig, gate)
    }

    type State = Vec<super::super::view::PreviewState>;

    fn state(rig: &Rig, cx: &mut TestAppContext) -> State {
        rig.with(cx, |composer, _, cx| composer.read(cx).preview_state())
    }

    fn widths(rig: &Rig, cx: &mut TestAppContext) -> Vec<(String, Option<i32>)> {
        state(rig, cx)
            .into_iter()
            .map(|(name, info, _)| (name, info.map(|info| info.0)))
            .collect()
    }

    fn pending(rig: &Rig, cx: &mut TestAppContext) -> usize {
        rig.with(cx, |composer, _, cx| composer.read(cx).decodes_pending())
    }

    fn preview_image(rig: &Rig, cx: &mut TestAppContext, index: usize) -> Arc<RenderImage> {
        rig.with(cx, |composer, _, cx| composer.read(cx).preview_image(index))
            .expect("a preview image")
    }

    fn in_atlas(rig: &Rig, cx: &mut TestAppContext, image: &Arc<RenderImage>) -> bool {
        rig.with(cx, |_, window, _| window.has_image_atlas_entry(image))
    }

    fn remove(rig: &Rig, cx: &mut TestAppContext, index: u64) {
        let id = ElementId::NamedChild(
            Arc::new(ElementId::NamedInteger("composer-file".into(), index)),
            "remove".into(),
        );
        rig.click(cx, id);
    }

    fn switch(rig: &Rig, cx: &mut TestAppContext, id: &str) {
        let conversation = channel(id);
        rig.with(cx, |composer, window, cx| {
            composer.update(cx, |c, cx| c.set_conversation(conversation, window, cx))
        });
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("composer-previews-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[gpui_kit::test]
    fn three_queued_pictures_decode_one_at_a_time_and_cancelling_starts_the_next(
        cx: &mut TestAppContext,
    ) {
        let (rig, gate) = gated(cx);
        add_files(&rig, cx, vec![file("a.png"), file("b.png"), file("c.png")]);
        assert_eq!(gate.started(), 1, "only one decode runs at once");
        assert_eq!(pending(&rig, cx), 1);
        remove(&rig, cx, 0);
        assert!(
            !gate.waiting("a.png"),
            "the removed file's decode is cancelled"
        );
        assert_eq!(
            gate.started(),
            2,
            "the next starts when the running one is cancelled"
        );
        gate.finish("b.png", Some(20));
        cx.run_until_parked();
        assert_eq!(gate.started(), 3, "and when one lands");
        gate.finish("c.png", Some(30));
        cx.run_until_parked();
        assert_eq!(
            widths(&rig, cx),
            [("b.png".into(), Some(20)), ("c.png".into(), Some(30))]
        );
    }

    #[gpui_kit::test]
    fn a_failed_decode_lets_the_next_queued_picture_start(cx: &mut TestAppContext) {
        let (rig, gate) = gated(cx);
        add_files(&rig, cx, vec![file("x.png"), file("y.png")]);
        assert_eq!(gate.started(), 1);
        gate.finish("x.png", None);
        cx.run_until_parked();
        assert_eq!(gate.started(), 2, "y starts when x fails");
        gate.finish("y.png", Some(7));
        cx.run_until_parked();
        assert_eq!(
            state(&rig, cx),
            [
                ("x.png".into(), None, false),
                ("y.png".into(), Some((7, 1, [0, 0, 0, 0])), true),
            ]
        );
    }

    #[gpui_kit::test]
    fn a_file_removed_while_it_decodes_leaves_nothing(cx: &mut TestAppContext) {
        let (rig, gate) = gated(cx);
        add_files(&rig, cx, vec![file("a.png")]);
        assert_eq!(pending(&rig, cx), 1);
        remove(&rig, cx, 0);
        assert_eq!(pending(&rig, cx), 0);
        assert!(!gate.waiting("a.png"));
        // A late answer has nowhere to go.
        gate.finish("a.png", Some(9));
        cx.run_until_parked();
        assert!(state(&rig, cx).is_empty());
    }

    #[gpui_kit::test]
    fn removing_a_file_drops_its_picture(cx: &mut TestAppContext) {
        let (rig, gate) = gated(cx);
        add_files(&rig, cx, vec![file("a.png"), file("b.txt")]);
        gate.finish("a.png", Some(9));
        cx.run_until_parked();
        let image = preview_image(&rig, cx, 0);
        assert!(in_atlas(&rig, cx, &image), "the drawn tile is in the atlas");
        remove(&rig, cx, 1);
        assert!(
            in_atlas(&rig, cx, &image),
            "a file with no picture leaves it"
        );
        remove(&rig, cx, 0);
        assert!(
            !in_atlas(&rig, cx, &image),
            "removing the file drops its tile"
        );
    }

    #[gpui_kit::test]
    fn a_sent_files_picture_is_dropped(cx: &mut TestAppContext) {
        let (rig, gate) = gated(cx);
        add_files(&rig, cx, vec![file("a.png"), file("b.png")]);
        gate.finish("a.png", Some(9));
        cx.run_until_parked();
        let image = preview_image(&rig, cx, 0);
        assert!(in_atlas(&rig, cx, &image), "the drawn tile is in the atlas");
        // b is still decoding when the message goes.
        rig.press(cx, "enter");
        assert_eq!(rig.log.borrow().sends[0].2, 2);
        assert!(!in_atlas(&rig, cx, &image), "the sent file's tile is gone");
        assert_eq!(pending(&rig, cx), 0);
        assert!(!gate.waiting("b.png"));
    }

    #[gpui_kit::test]
    fn switching_conversation_and_back_shows_the_preview_again(cx: &mut TestAppContext) {
        let (rig, gate) = gated(cx);
        add_files(&rig, cx, vec![file("a.png"), file("b.png")]);
        gate.finish("a.png", Some(11));
        cx.run_until_parked();
        assert_eq!(gate.started(), 2, "b starts when a lands");
        // b is unfinished when the user leaves: its decode stops, a's picture is kept.
        switch(&rig, cx, "b");
        assert_eq!(pending(&rig, cx), 0);
        assert!(!gate.waiting("b.png"));
        assert!(state(&rig, cx).is_empty());
        switch(&rig, cx, "a");
        assert_eq!(gate.started(), 3, "only b decodes again");
        gate.finish("b.png", Some(12));
        cx.run_until_parked();
        assert_eq!(
            widths(&rig, cx),
            [("a.png".into(), Some(11)), ("b.png".into(), Some(12))]
        );
    }

    #[gpui_kit::test]
    fn a_broken_picture_keeps_the_paperclip_and_is_not_tried_again(cx: &mut TestAppContext) {
        let rig = rig(cx);
        let broken = scratch("broken.png");
        std::fs::write(&broken, b"not a png").unwrap();
        add_files(&rig, cx, vec![PendingAttachment::from_path(&broken)]);
        cx.run_until_parked();
        assert_eq!(state(&rig, cx), [("broken.png".into(), None, false)]);
        assert_eq!(pending(&rig, cx), 0);
    }

    #[gpui_kit::test]
    fn a_real_picture_is_decoded_once_and_shrunk(cx: &mut TestAppContext) {
        let rig = rig(cx);
        let path = scratch("wide.png");
        image::RgbaImage::new(400, 200).save(&path).unwrap();
        add_files(&rig, cx, vec![PendingAttachment::from_path(&path)]);
        cx.run_until_parked();
        let state = state(&rig, cx);
        let (_, info, is_picture) = &state[0];
        let (width, frames, _) = info.expect("a preview");
        // The test window is at scale 2: 64 * 1.25 * 2 = 160 px for the short side.
        assert_eq!((width, frames), (320, 1));
        assert!(*is_picture);
    }

    #[gpui_kit::test]
    fn a_picture_over_the_size_cap_is_skipped(cx: &mut TestAppContext) {
        let rig = rig_with_limit(cx, Some(100 * 1024 * 1024));
        let path = scratch("huge.png");
        // A real picture with zeros after it: it would decode if the cap didn't stop it.
        image::RgbaImage::new(8, 8).save(&path).unwrap();
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(25 * 1024 * 1024 + 1).unwrap();
        add_files(&rig, cx, vec![PendingAttachment::from_path(&path)]);
        cx.run_until_parked();
        assert_eq!(state(&rig, cx), [("huge.png".into(), None, false)]);
        std::fs::remove_file(&path).ok();
    }

    #[gpui_kit::test]
    fn a_red_picture_stays_red_and_a_blue_one_stays_blue(cx: &mut TestAppContext) {
        let rig = rig(cx);
        let red = scratch("red.png");
        let blue = scratch("blue.png");
        image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]))
            .save(&red)
            .unwrap();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 0, 255, 255]))
            .save(&blue)
            .unwrap();
        add_files(
            &rig,
            cx,
            vec![
                PendingAttachment::from_path(&red),
                PendingAttachment::from_path(&blue),
            ],
        );
        cx.run_until_parked();
        let state = state(&rig, cx);
        let (_, red_info, _) = &state[0];
        let (_, blue_info, _) = &state[1];
        // BGRA: red is [0, 0, 255] and blue [255, 0, 0].
        assert_eq!(red_info.expect("red preview").2, [0, 0, 255, 255]);
        assert_eq!(blue_info.expect("blue preview").2, [255, 0, 0, 255]);
        std::fs::remove_file(&red).ok();
        std::fs::remove_file(&blue).ok();
    }

    #[gpui_kit::test]
    fn an_animated_picture_gives_its_first_frame(cx: &mut TestAppContext) {
        let rig = rig(cx);
        let path = scratch("two-frames.gif");
        let frames = [[255, 0, 0, 255], [0, 0, 255, 255]].map(|rgba| {
            let mut picture = image::RgbaImage::new(100, 50);
            picture.pixels_mut().for_each(|pixel| pixel.0 = rgba);
            image::Frame::new(picture)
        });
        let mut encoder =
            image::codecs::gif::GifEncoder::new(std::fs::File::create(&path).unwrap());
        encoder.encode_frames(frames).unwrap();
        drop(encoder);
        add_files(&rig, cx, vec![PendingAttachment::from_path(&path)]);
        cx.run_until_parked();
        let state = state(&rig, cx);
        let (width, frames, pixel) = state[0].1.expect("a preview");
        assert_eq!(frames, 1);
        assert!(width <= 100);
        // BGRA: the first frame is red.
        assert_eq!(pixel, [0, 0, 255, 255]);
    }
}

#[gpui_kit::test]
fn here_says_who_it_notifies(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.typed(cx, "@he");
    let names: Vec<String> = rig.with(cx, |_, window, _| {
        window
            .find_all_by_role(Role::ListBoxOption)
            .iter()
            .filter_map(|option| option.label().map(str::to_owned))
            .collect()
    });
    assert_eq!(names, ["@here, Notify online members in this channel"]);
}
