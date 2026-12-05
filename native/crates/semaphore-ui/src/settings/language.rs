//! Settings > Language: the spellcheck. "Check spelling" and the languages are this device's
//! (the owner keeps them in the app's local settings and calls `spell::Spelling::configure`); the
//! personal dictionary is the user's own, from `Core::dictionary`, and its words are edited in a
//! dialog. The web has no such tab: browsers spellcheck there.

use super::shell::{caption, section, tab_page};
use crate::kit::{
    Alert, Button, Checkbox, Dialog, IconButton, IconButtonVariant, Severity, Switch, TextField,
    Variant, spacing, text, text_state,
};
use crate::spell::SpellLanguage;
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{DictionaryView, LoadState};
use semaphore_design::LoungeIcon;

/// Under the dictionary line on a server older than the synced dictionary.
pub const DICTIONARY_LOCAL_ONLY: &str =
    "Saved on this device. Your server doesn't sync your dictionary.";

/// What the tab shows and edits of this device's settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageState {
    pub check_spelling: bool,
    /// The dictionaries to check with, at least one while spelling is on.
    pub languages: Vec<SpellLanguage>,
}

impl Default for LanguageState {
    fn default() -> Self {
        Self {
            check_spelling: true,
            languages: vec![SpellLanguage::EnUs],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LanguageEvent {
    /// Any change to the device's settings, at once: the owner saves it and configures spelling.
    Changed(LanguageState),
    /// The dictionary dialog's Add: `Core::add_dictionary_word`.
    AddWord(String),
    /// A word's remove button: `Core::remove_dictionary_word`.
    RemoveWord(String),
    /// The dictionary failed to load and the user asked again: `Core::retry_failed`.
    Retry,
}

pub struct LanguageSettings {
    state: LanguageState,
    dictionary: DictionaryView,
    editing: bool,
    new_word: Entity<InputState>,
}

impl EventEmitter<LanguageEvent> for LanguageSettings {}

impl LanguageSettings {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            state: LanguageState::default(),
            dictionary: DictionaryView::default(),
            editing: false,
            new_word: text_state(window, cx, false),
        }
    }

    /// The device's settings, as the owner stored them.
    pub fn set_state(&mut self, state: LanguageState, cx: &mut Context<Self>) {
        self.state = state;
        cx.notify();
    }

    pub fn state(&self) -> &LanguageState {
        &self.state
    }

    /// `Core::dictionary`, read again on `ViewChanged { Dictionary }`.
    pub fn set_dictionary(&mut self, view: DictionaryView, cx: &mut Context<Self>) {
        self.dictionary = view;
        cx.notify();
    }

    /// Opens the dictionary dialog, as its Edit link does.
    pub fn open_dictionary(&mut self, cx: &mut Context<Self>) {
        self.editing = true;
        cx.notify();
    }

    fn change(&mut self, change: impl FnOnce(&mut LanguageState), cx: &mut Context<Self>) {
        let mut next = self.state.clone();
        change(&mut next);
        // Spelling needs a language: the last one can't be unticked.
        if next.languages.is_empty() {
            return;
        }
        next.languages.sort();
        if next != self.state {
            self.state = next.clone();
            cx.emit(LanguageEvent::Changed(next));
            cx.notify();
        }
    }

    fn add_typed_word(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let word = self.new_word.read(cx).value().trim().to_owned();
        if semaphore_core::commands::dictionary::dictionary_word(&word).is_none() {
            return;
        }
        self.new_word
            .update(cx, |field, cx| field.set_value("", window, cx));
        cx.emit(LanguageEvent::AddWord(word));
    }

    fn dictionary_line(&self, cx: &mut Context<Self>) -> AnyElement {
        let secondary = cx.sem().role.text_secondary;
        match &self.dictionary.state {
            LoadState::Failed { .. } => Alert::new(
                "language-dictionary-failed",
                Severity::Danger,
                "Couldn't load your dictionary.",
            )
            .action("Try again", {
                let view = cx.weak_entity();
                move |_, cx| {
                    view.update(cx, |_, cx| cx.emit(LanguageEvent::Retry)).ok();
                }
            })
            .into_any_element(),
            state => {
                let count = self.dictionary.words.len();
                let words = if matches!(state, LoadState::Loading) {
                    "Loading your dictionary…".to_owned()
                } else if count == 1 {
                    "1 word in your dictionary".to_owned()
                } else {
                    format!("{count} words in your dictionary")
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(spacing(1.))
                            .child(
                                div()
                                    .id("language-dictionary-count")
                                    .test_support()
                                    .child(text(Variant::Body2, words).text_color(secondary)),
                            )
                            .child(text(Variant::Body2, "·").text_color(secondary))
                            .child(
                                Button::new("language-dictionary-edit", "Edit")
                                    .text()
                                    .disabled(matches!(state, LoadState::Loading))
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.open_dictionary(cx)),
                                    ),
                            ),
                    )
                    .children(
                        (!self.dictionary.synced && *state == LoadState::Ready).then(|| {
                            div()
                                .id("language-dictionary-local-only")
                                .test_support()
                                .child(
                                    text(Variant::Caption, DICTIONARY_LOCAL_ONLY)
                                        .text_color(secondary),
                                )
                        }),
                    )
                    .into_any_element()
            }
        }
    }

    fn dictionary_dialog(&self, cx: &mut Context<Self>) -> Option<Dialog> {
        if !self.editing {
            return None;
        }
        let sem = cx.sem().clone();
        let rows = self
            .dictionary
            .words
            .iter()
            .enumerate()
            .map(|(index, word)| {
                let view = cx.weak_entity();
                let removed = word.clone();
                div()
                    .id(("dictionary-word", index))
                    .test_support()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(spacing(1.))
                    .py(px(2.))
                    .child(text(Variant::Body1, word.clone()).text_color(sem.role.text))
                    .child(
                        IconButton::new(
                            ("dictionary-remove", index),
                            LoungeIcon::X,
                            format!("Remove {word}"),
                        )
                        .small()
                        .variant(IconButtonVariant::Ghost)
                        .on_click(move |_, _, cx| {
                            view.update(cx, |_, cx| {
                                cx.emit(LanguageEvent::RemoveWord(removed.clone()))
                            })
                            .ok();
                        }),
                    )
            });
        let empty = self.dictionary.words.is_empty().then(|| {
            text(
                Variant::Body2,
                "No words yet. Right-click a word marked as misspelled to add it.",
            )
            .text_color(sem.role.text_secondary)
        });
        let full =
            self.dictionary.words.len() >= self.dictionary.limit && self.dictionary.limit > 0;
        let add = div()
            .flex()
            .items_center()
            .gap(spacing(1.))
            .on_action(
                cx.listener(|this, _: &gpui_kit::component::input::Enter, window, cx| {
                    this.add_typed_word(window, cx)
                }),
            )
            .child(
                div().flex_1().child(
                    TextField::new("dictionary-new-word", &self.new_word, "Add a word")
                        .label_hidden()
                        .placeholder("Add a word")
                        .disabled(full),
                ),
            )
            .child(
                Button::new("dictionary-add", "Add")
                    .soft()
                    .disabled(full)
                    .on_click(cx.listener(|this, _, window, cx| this.add_typed_word(window, cx))),
            );
        let failed = self.dictionary.save_failed.then(|| {
            Alert::new(
                "dictionary-save-failed",
                Severity::Danger,
                "Couldn't save the change. Try again.",
            )
        });
        let body = div()
            .flex()
            .flex_col()
            .gap(spacing(1.5))
            .child(
                text(
                    Variant::Body2,
                    "Words here are never marked as misspelled. Only you see them.",
                )
                .text_color(sem.role.text_secondary),
            )
            .child(add)
            .children(failed)
            .child(
                div()
                    .id("dictionary-words")
                    .test_support()
                    .role(Role::List)
                    .aria_label("Your dictionary")
                    .max_h(px(280.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .children(rows)
                    .children(empty),
            );
        let close = cx.weak_entity();
        let done = cx.weak_entity();
        Some(
            Dialog::new("dictionary-dialog", "Your dictionary")
                .body(body)
                .action(Button::new("dictionary-done", "Done").primary().on_click(
                    move |_, _, cx| {
                        done.update(cx, |this, cx| {
                            this.editing = false;
                            cx.notify();
                        })
                        .ok();
                    },
                ))
                .on_close(move |_, cx| {
                    close
                        .update(cx, |this, cx| {
                            this.editing = false;
                            cx.notify();
                        })
                        .ok();
                }),
        )
    }
}

impl Render for LanguageSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        let check = Switch::new(
            "language-check-spelling",
            "Check spelling",
            self.state.check_spelling,
        )
        .description("Underline misspelled words as you type a message.")
        .on_change(move |on, _, cx| {
            view.update(cx, |this, cx| this.change(|s| s.check_spelling = on, cx))
                .ok();
        });
        let single = self.state.languages.len() == 1;
        let languages = SpellLanguage::ALL.into_iter().map(|language| {
            let view = cx.weak_entity();
            let checked = self.state.languages.contains(&language);
            Checkbox::new(
                SharedString::from(format!("language-{}", language.code())),
                language.label(),
                checked,
            )
            // The last language stays: spelling needs one.
            .disabled(!self.state.check_spelling || (checked && single))
            .on_change(move |on, _, cx| {
                view.update(cx, |this, cx| {
                    this.change(
                        |s| {
                            s.languages.retain(|l| *l != language);
                            if on {
                                s.languages.push(language);
                            }
                        },
                        cx,
                    )
                })
                .ok();
            })
        });
        let body = div()
            .flex()
            .flex_col()
            .gap(spacing(3.))
            .child(check)
            .child(
                section("Languages", cx)
                    .child(caption(
                        "Words are checked against every language ticked here.",
                        cx,
                    ))
                    .child(div().flex().flex_col().gap(spacing(1.)).children(languages)),
            )
            .child(section("Your dictionary", cx).child(self.dictionary_line(cx)));
        let dialog = self.dictionary_dialog(cx);
        div()
            .relative()
            .size_full()
            .child(tab_page(
                "language-settings",
                "Language",
                None,
                Vec::new(),
                body,
                cx,
            ))
            .children(dialog)
    }
}
