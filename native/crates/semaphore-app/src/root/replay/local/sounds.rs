//! "Sound in the clip" over a recording on this computer: which switches can be on, whose voices
//! the chosen part holds, and what happens when voices go while the dialog is open.
//!
//! The recording's files are looked at every half second while the dialog is open (and as the
//! range or the preview changes), off the UI thread and one look at a time: a voice can be
//! deleted at any moment. When one is, the preview opens again where it is, the loudness is made
//! again and the dialog says whose went.

use super::ServerRoot;
use crate::local_replays::{Files, Part};
use gpui_kit::*;
use semaphore_core::Core;
use semaphore_core::model::ReplayVoiceRules;
use semaphore_core::wording;
use semaphore_media_livekit::ReplayRecorded;
use semaphore_replay::ClipSound;
use semaphore_ui::replay::{SoundChoices, SoundNotes};
use std::collections::BTreeSet;
use std::sync::{Arc, Weak};
use std::time::Duration;

const EVERY: Duration = Duration::from_millis(500);

pub(in crate::root) struct Sounds {
    looking: bool,
    /// Asked again while a look was under way.
    again: bool,
    /// The files of the last look, and the voices the whole of them held: the people, and our
    /// own mic.
    heard: Option<(Weak<Files>, BTreeSet<String>, bool)>,
    /// Whose voices went while the dialog was open.
    removed: BTreeSet<String>,
    all_removed: bool,
    _ticks: Task<()>,
}

impl Sounds {
    pub(super) fn new(window: &mut Window, cx: &mut Context<ServerRoot>) -> Self {
        let ticks = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(EVERY).await;
                let looked = this.update_in(cx, |root, window, cx| root.look_at_sounds(window, cx));
                if looked.is_err() {
                    break;
                }
            }
        });
        Self {
            looking: false,
            again: false,
            heard: None,
            removed: BTreeSet::new(),
            all_removed: false,
            _ticks: ticks,
        }
    }
}

pub(in crate::root::replay) fn choices(sound: ClipSound) -> SoundChoices {
    SoundChoices {
        system: sound.system,
        microphone: sound.mic,
        voices: sound.others,
    }
}

/// The names of `people`, in order: as core has seen them in the call, else as they are in it now.
fn names<'a>(
    core: &Core,
    rules: &ReplayVoiceRules,
    people: impl IntoIterator<Item = &'a String>,
) -> Vec<String> {
    let mut names: Vec<String> = people
        .into_iter()
        .map(|id| {
            rules.names.get(id).cloned().unwrap_or_else(|| {
                core.voice()
                    .participants
                    .into_iter()
                    .find(|person| person.identity == *id)
                    .map(|person| person.user.display_name.unwrap_or(person.user.username))
                    .unwrap_or_else(|| "Someone".to_owned())
            })
        })
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

fn refs(names: &[String]) -> Vec<&str> {
    names.iter().map(String::as_str).collect()
}

impl ServerRoot {
    pub(in crate::root::replay) fn look_at_sounds(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(exec) = self.services.as_ref().map(|services| services.exec.clone()) else {
            return;
        };
        let Some(capture) = &mut self.replay.capture else {
            return;
        };
        let Some(local) = &mut capture.local else {
            return;
        };
        // The preview's files are what a trim is taken from.
        let Some(trim) = &local.trim else {
            return;
        };
        if local.sounds.looking {
            local.sounds.again = true;
            return;
        }
        let dialog = capture.dialog.read(cx);
        let part = match dialog.trim().read(cx).trim() {
            Some(range) => Part::Trim {
                start_us: trim.start_us,
                start_ms: range.start_ms,
                end_ms: range.end_ms,
                length_seconds: trim.seconds,
            },
            None => Part::Last {
                seconds: dialog.last_seconds(cx),
            },
        };
        local.sounds.looking = true;
        let files = trim.files.clone();
        let seen = Arc::downgrade(&files);
        let of = capture.dialog.entity_id();
        exec.run(
            window,
            cx,
            async move {
                tokio::task::spawn_blocking(move || (files.recorded(part), files.recorded_at_all()))
                    .await
            },
            move |root, looked, window, cx| {
                let Some(local) = root
                    .replay
                    .capture
                    .as_mut()
                    .filter(|capture| capture.dialog.entity_id() == of)
                    .and_then(|capture| capture.local.as_mut())
                else {
                    return;
                };
                local.sounds.looking = false;
                let again = std::mem::take(&mut local.sounds.again);
                if let Ok((range, whole)) = looked {
                    root.take_sounds(seen, range, whole, cx);
                }
                if again {
                    root.look_at_sounds(window, cx);
                }
            },
        );
    }

    /// `of`: the files looked at. `range`: what the chosen part holds; `whole`: everything they
    /// hold.
    fn take_sounds(
        &mut self,
        of: Weak<Files>,
        range: ReplayRecorded,
        whole: ReplayRecorded,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = self.core() else {
            return;
        };
        let Some(capture) = &mut self.replay.capture else {
            return;
        };
        let Some(local) = &mut capture.local else {
            return;
        };
        let Some(held) = local.watch.held() else {
            return;
        };
        let rules = core.replay_voice_rules();
        let wanted = local.replays.voices_wanted();
        let made = local.replays.voices_recorded(held.recording);
        let accepted = rules.accepted || local.replays.voices_accepted(held.recording);
        let people: BTreeSet<String> = range.sounds.people.into_iter().collect();
        let said = (!people.is_empty()).then(|| {
            let mut said = wording::name_list(&refs(&names(&core, &rules, &people)));
            if !range.left_out.is_empty() {
                let left_out = names(&core, &rules, &range.left_out);
                said.push('\n');
                said.push_str(&wording::voices_not_included(&refs(&left_out)));
            }
            said
        });
        let notes = SoundNotes {
            system_off: (!range.sounds.share).then_some(wording::NO_SYSTEM_SOUND),
            microphone_off: (!range.sounds.mic).then_some(if made {
                wording::NO_MICROPHONE_SOUND
            } else {
                wording::VOICES_NOT_RECORDED
            }),
            voices_off: people.is_empty().then_some(if !made {
                wording::VOICES_NOT_RECORDED
            } else if !accepted && rules.unsupported {
                wording::VOICES_SERVER_TOO_OLD
            } else if !accepted {
                wording::VOICES_SERVER_NOT_TOLD
            } else {
                wording::NOBODY_ELSE_RECORDED
            }),
            voices: said,
        };

        let now: BTreeSet<String> = whole.sounds.people.iter().cloned().collect();
        let sounds = &mut local.sounds;
        let mut went = false;
        if let Some((files, before, mic)) = sounds.heard.take() {
            let mic_went = mic && !whole.sounds.mic;
            // The same files lose nothing on their own: what is missing was deleted. A newer
            // copy of the recording also no longer holds what has rolled off its start.
            let same = files.ptr_eq(&of);
            if !wanted || (same && mic_went) {
                // Switched off, also if on again since: every voice goes.
                if mic_went || before.difference(&now).next().is_some() {
                    sounds.all_removed = true;
                    went = true;
                }
            } else {
                for person in before.difference(&now) {
                    if same || whole.left_out.contains(person) || rules.refused.contains_key(person)
                    {
                        sounds.removed.insert(person.clone());
                        went = true;
                    }
                }
            }
        }
        sounds.heard = Some((of, now, whole.sounds.mic));
        let removed = if sounds.all_removed {
            Some(wording::VOICES_REMOVED.to_owned())
        } else {
            (!sounds.removed.is_empty())
                .then(|| wording::voices_removed(&refs(&names(&core, &rules, &sounds.removed))))
        };
        capture.dialog.update(cx, |dialog, cx| {
            dialog.set_sound_notes(notes, cx);
            dialog.set_voices_removed(removed, cx);
        });
        if went {
            self.reload_sound(cx);
        }
    }

    /// A switch in the dialog changed: it is this computer's choice from here on.
    pub(in crate::root::replay) fn choose_sounds(
        &mut self,
        chosen: SoundChoices,
        cx: &mut Context<Self>,
    ) {
        let Some(replays) = self.local_replays() else {
            return;
        };
        let sound = ClipSound {
            system: chosen.system,
            mic: chosen.microphone,
            others: chosen.voices,
        };
        replays.set_clip_sound(sound);
        cx.emit(super::ServerEvent::ClipSound(sound));
        self.reload_sound(cx);
    }

    /// The preview's sound changed: it opens again where it is, and its loudness is made again.
    fn reload_sound(&mut self, cx: &mut Context<Self>) {
        let Some(capture) = &mut self.replay.capture else {
            return;
        };
        let Some(local) = &mut capture.local else {
            return;
        };
        let Some(trim) = &mut local.trim else {
            return;
        };
        let Some(id) = local.replays.renew_preview(&trim.id) else {
            return;
        };
        trim.id.clone_from(&id);
        capture
            .dialog
            .update(cx, |dialog, cx| dialog.reload_preview(id, cx));
        #[cfg(feature = "player")]
        self.remake_loudness(cx);
    }
}
