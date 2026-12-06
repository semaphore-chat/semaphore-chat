//! The composer's spellcheck: wavy underlines under misspelled words, checked off the UI thread a
//! moment after typing stops, and the right-click menu's suggestions, "Add to dictionary" and
//! "Ignore in this message". The rules and the dictionaries are `crate::spell`'s.
//!
//! The underlines are the field's text decorations (the vendored `gpui-base` patch): an edit drops
//! the ones it touches and slides the rest, so they never point at the wrong text between checks.

use super::model::ComposerEvent;
use super::view::Composer;
use crate::spell::{SpellSnapshot, Spelling};
use crate::theme::SemTheme;
use gpui_kit::component::input::{Copy, Cut, Paste, SelectAll, TextDecoration};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::time::Duration;

/// How long typing must pause before the text is checked.
pub(super) const SPELL_DELAY: Duration = Duration::from_millis(300);
/// The most misspelled words a check works out suggestions for ahead of the menu.
const SUGGEST_AHEAD: usize = 20;

actions!(
    composer_spelling,
    [
        UseSuggestion0,
        UseSuggestion1,
        UseSuggestion2,
        UseSuggestion3,
        UseSuggestion4,
        AddToDictionary,
        IgnoreSpelling
    ]
);

/// What one composer keeps for its spellcheck.
#[derive(Default)]
pub(super) struct SpellState {
    /// The check waiting for typing to pause, or running.
    task: Option<Task<()>>,
    /// "Ignore in this message": forgotten when the message is sent or the conversation changes.
    pub(super) ignored: HashSet<String>,
    /// Suggestions worked out by the last check, by word.
    suggestions: HashMap<String, Vec<String>>,
    /// The word the open menu is about, and its suggestions.
    target: Option<MenuTarget>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct MenuTarget {
    pub range: Range<usize>,
    pub word: String,
    pub suggestions: Vec<String>,
}

/// One row of the field's right-click menu, before it becomes a [`NativeMenu`].
#[derive(Clone, Debug, PartialEq)]
pub(super) enum MenuRow {
    Suggestion(usize, String),
    NoSuggestions,
    AddToDictionary,
    Ignore,
    Separator,
    Cut { disabled: bool },
    Copy { disabled: bool },
    Paste,
    SelectAll,
}

/// The menu for a right-click: a misspelled word's rows, then the editing rows.
pub(super) fn menu_rows(target: Option<&MenuTarget>, has_selection: bool) -> Vec<MenuRow> {
    let mut rows = Vec::new();
    if let Some(target) = target {
        if target.suggestions.is_empty() {
            rows.push(MenuRow::NoSuggestions);
        }
        rows.extend(
            target
                .suggestions
                .iter()
                .enumerate()
                .map(|(index, word)| MenuRow::Suggestion(index, word.clone())),
        );
        rows.extend([
            MenuRow::Separator,
            MenuRow::AddToDictionary,
            MenuRow::Ignore,
        ]);
        rows.push(MenuRow::Separator);
    }
    rows.extend([
        MenuRow::Cut {
            disabled: !has_selection,
        },
        MenuRow::Copy {
            disabled: !has_selection,
        },
        MenuRow::Paste,
    ]);
    if target.is_none() {
        rows.extend([MenuRow::Separator, MenuRow::SelectAll]);
    }
    rows
}

fn native(rows: Vec<MenuRow>, menu: NativeMenu) -> NativeMenu {
    rows.into_iter().fold(menu, |menu, row| match row {
        MenuRow::Suggestion(index, word) => {
            let action: Box<dyn Action> = match index {
                0 => Box::new(UseSuggestion0),
                1 => Box::new(UseSuggestion1),
                2 => Box::new(UseSuggestion2),
                3 => Box::new(UseSuggestion3),
                _ => Box::new(UseSuggestion4),
            };
            menu.menu(word, action)
        }
        MenuRow::NoSuggestions => {
            menu.menu_with_disabled("No suggestions", true, Box::new(IgnoreSpelling))
        }
        MenuRow::AddToDictionary => menu.menu("Add to dictionary", Box::new(AddToDictionary)),
        MenuRow::Ignore => menu.menu("Ignore in this message", Box::new(IgnoreSpelling)),
        MenuRow::Separator => menu.separator(),
        MenuRow::Cut { disabled } => menu.menu_with_disabled("Cut", disabled, Box::new(Cut)),
        MenuRow::Copy { disabled } => menu.menu_with_disabled("Copy", disabled, Box::new(Copy)),
        MenuRow::Paste => menu.menu("Paste", Box::new(Paste)),
        MenuRow::SelectAll => menu.menu("Select All", Box::new(SelectAll)),
    })
}

/// The wavy underline a misspelled word gets.
fn underline(cx: &App) -> HighlightStyle {
    HighlightStyle {
        underline: Some(UnderlineStyle {
            color: Some(cx.sem().role.danger),
            thickness: px(1.),
            wavy: true,
        }),
        ..Default::default()
    }
}

/// The word as it goes in the dictionary: a plain apostrophe, and without a possessive `'s` (the
/// check accepts the possessive of a dictionary word).
pub(super) fn dictionary_form(word: &str) -> String {
    let word = crate::spell::normalized(word);
    match word.strip_suffix("'s") {
        Some(stem) if crate::spell::is_checkable(stem) => stem.to_owned(),
        _ => word,
    }
}

impl Composer {
    /// Checks the text after [`SPELL_DELAY`], off the UI thread. Called whenever the text or the
    /// caret moves, and when the spelling settings change. With spelling off it clears the marks.
    pub(super) fn schedule_spellcheck(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(snapshot) = Spelling::snapshot(cx) else {
            self.spell.task = None;
            self.set_misspelled(Vec::new(), HashMap::new(), cx);
            return;
        };
        let field = self.field().read(cx);
        let text = field.value().to_string();
        let caret = field.cursor();
        let ignored = self.spell.ignored.clone();
        let known: HashSet<String> = self.spell.suggestions.keys().cloned().collect();
        self.spell.task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SPELL_DELAY).await;
            let checked = text.clone();
            let (ranges, suggestions) = cx
                .background_spawn(async move {
                    check(&snapshot, &checked, Some(caret), &ignored, &known)
                })
                .await;
            this.update(cx, |this, cx| {
                // Typing since: the ranges are for other text, and a newer check is on its way.
                if this.value(cx).as_ref() == text {
                    this.set_misspelled(ranges, suggestions, cx);
                }
            })
            .ok();
        }));
    }

    /// The check, at once and on this thread: for stories and tests.
    #[cfg(any(test, feature = "stories"))]
    pub(super) fn spellcheck_now(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot) = Spelling::snapshot(cx) else {
            return;
        };
        let text = self.value(cx).to_string();
        let (ranges, suggestions) =
            check(&snapshot, &text, None, &self.spell.ignored, &HashSet::new());
        self.set_misspelled(ranges, suggestions, cx);
    }

    fn set_misspelled(
        &mut self,
        ranges: Vec<Range<usize>>,
        suggestions: HashMap<String, Vec<String>>,
        cx: &mut Context<Self>,
    ) {
        self.spell.suggestions.extend(suggestions);
        let style = underline(cx);
        let decorations = ranges
            .into_iter()
            .map(|range| TextDecoration::new(range, style))
            .collect();
        self.field()
            .update(cx, |field, cx| field.set_text_decorations(decorations, cx));
    }

    /// The misspelled words as they stand now, as byte ranges.
    pub(super) fn misspelled_ranges(&self, cx: &App) -> Vec<Range<usize>> {
        self.field()
            .read(cx)
            .text_decorations()
            .iter()
            .map(|decoration| decoration.range.clone())
            .collect()
    }

    /// Builds the right-click menu: a right-click puts the caret where it was, so the word under
    /// it is the one at the caret.
    pub(super) fn spelling_menu(&mut self, menu: NativeMenu, cx: &mut Context<Self>) -> NativeMenu {
        let field = self.field().read(cx);
        let caret = field.cursor();
        let selection = field.selected_range();
        let text = field.value().to_string();
        let range = self
            .misspelled_ranges(cx)
            .into_iter()
            .find(|range| range.start <= caret && caret <= range.end && selection.is_empty());
        self.spell.target = range.map(|range| {
            let word = text[range.clone()].to_owned();
            let suggestions = match self.spell.suggestions.get(&word) {
                Some(found) => found.clone(),
                None => Spelling::snapshot(cx)
                    .map(|snapshot| snapshot.suggest(&word))
                    .unwrap_or_default(),
            };
            MenuTarget {
                range,
                word,
                suggestions,
            }
        });
        native(
            menu_rows(self.spell.target.as_ref(), !selection.is_empty()),
            menu,
        )
    }

    #[cfg(test)]
    pub(super) fn menu_target(&self) -> Option<&MenuTarget> {
        self.spell.target.as_ref()
    }

    /// Puts a suggestion in place of the word, as one undoable edit.
    pub(super) fn use_suggestion(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.spell.target.take() else {
            return;
        };
        let Some(replacement) = target.suggestions.get(index) else {
            return;
        };
        let text = self.value(cx).to_string();
        // The text moved on since the menu opened: leave it.
        if text.get(target.range.clone()) != Some(target.word.as_str()) {
            return;
        }
        // Only the word's range: the other marks shift with the edit rather than being redrawn.
        self.replace_range_keeping_undo(target.range.clone(), replacement, window, cx);
    }

    /// "Add to dictionary": the owner adds it to the user's own dictionary; it stops being
    /// marked here at once.
    pub(super) fn add_to_dictionary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.spell.target.take() else {
            return;
        };
        self.spell.ignored.insert(target.word.clone());
        cx.emit(ComposerEvent::AddToDictionary {
            word: dictionary_form(&target.word),
        });
        self.unmark(&target.range, window, cx);
    }

    /// "Ignore in this message".
    pub(super) fn ignore_spelling(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.spell.target.take() else {
            return;
        };
        self.spell.ignored.insert(target.word);
        self.unmark(&target.range, window, cx);
    }

    fn unmark(&mut self, _: &Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let ignored = self.spell.ignored.clone();
        let text = self.value(cx).to_string();
        let style = underline(cx);
        let decorations = self
            .misspelled_ranges(cx)
            .into_iter()
            .filter(|range| !text.get(range.clone()).is_some_and(|w| ignored.contains(w)))
            .map(|range| TextDecoration::new(range, style))
            .collect();
        self.field()
            .update(cx, |field, cx| field.set_text_decorations(decorations, cx));
        // A check already on its way had the old list: start it again with this one.
        self.schedule_spellcheck(window, cx);
        self.focus(window, cx);
    }

    /// A new message (sent, or another conversation): "Ignore in this message" starts over, and so
    /// do the suggestions worked out for the last one.
    pub(super) fn reset_spelling(&mut self) {
        self.spell.ignored.clear();
        self.spell.target = None;
        self.spell.suggestions.clear();
    }

    /// The spelling settings or the personal words changed: suggestions from the old languages go,
    /// and the text is checked again.
    pub(super) fn spelling_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.spell.suggestions.clear();
        self.schedule_spellcheck(window, cx);
    }

    /// The actions the menu's rows dispatch, on the composer's root.
    pub(super) fn spelling_actions(
        &self,
        root: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        root.on_action(
            cx.listener(|this, _: &UseSuggestion0, window, cx| this.use_suggestion(0, window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &UseSuggestion1, window, cx| this.use_suggestion(1, window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &UseSuggestion2, window, cx| this.use_suggestion(2, window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &UseSuggestion3, window, cx| this.use_suggestion(3, window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &UseSuggestion4, window, cx| this.use_suggestion(4, window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &AddToDictionary, window, cx| this.add_to_dictionary(window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &IgnoreSpelling, window, cx| this.ignore_spelling(window, cx)),
        )
    }
}

/// The check itself, run in the background: the misspelled ranges, and suggestions for the first
/// few misspelled words not already worked out.
fn check(
    snapshot: &SpellSnapshot,
    text: &str,
    caret: Option<usize>,
    ignored: &HashSet<String>,
    known: &HashSet<String>,
) -> (Vec<Range<usize>>, HashMap<String, Vec<String>>) {
    let ranges = snapshot.misspelled(text, caret, ignored);
    let mut suggestions = HashMap::new();
    for range in &ranges {
        if suggestions.len() >= SUGGEST_AHEAD {
            break;
        }
        let word = &text[range.clone()];
        if !known.contains(word) && !suggestions.contains_key(word) {
            suggestions.insert(word.to_owned(), snapshot.suggest(word));
        }
    }
    (ranges, suggestions)
}
