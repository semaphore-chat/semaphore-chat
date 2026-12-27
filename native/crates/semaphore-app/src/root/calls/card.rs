//! The floating call card in the app (`semaphore_ui::shell::lounge::call::CallCard`): which
//! watched stream it plays, where it sits (`Settings::call_card`), and what its buttons do.
//!
//! - **When.** In a call (not joining), away from the call view, on a window wider than a phone
//!   and big enough for the narrowest card, while a watched stream is still published. Otherwise
//!   no card, and the call surface draws its own picture as before.
//! - **Which stream.** The call view's own (filling the window, spotlit, or pinned, else the last one
//!   opened from outside, as in Grid) while it is watched; else the latest watched share; else the latest watched camera.
//! - **Asking for video.** The card shares the surface's `DemandKeeper` (the two never both draw
//!   a picture): it asks for its stream at the card's size, and gives it back when it isn't drawn.
//! - **Mute stream.** A share's volume to 0, remembering what it was (`Calls::muted_from`);
//!   Unmute gives that back, 100 when nothing was kept. The same per-person volume the participant
//!   menu and the tile's speaker set.

use super::super::AppRoot;
use super::Calls;
use crate::settings::StoredCallCard;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{VoiceStatus, VoiceView};
use semaphore_ui::kit::WidthRange;
use semaphore_ui::kit::{Politeness, announce};
use semaphore_ui::shell::lounge::call::{
    BottomClear, CallCard, CallCardEvent, CallCardModel, CardCorner, CardPlace, CardStream,
    TileKind, card_label, max_width,
};
use semaphore_ui::voice::{
    StageMode, StageView, StreamKind, TileDemand, VoiceController as _, VoiceStageModel, Watch,
    display_name,
};
use std::collections::BTreeMap;
use std::rc::Rc;

/// Which watched stream the card plays (see the module docs). Only streams still published.
pub(super) fn pick_stream(
    voice: &VoiceView,
    watched: &[Watch],
    watched_at: &BTreeMap<Watch, u64>,
    view: Option<&StageView>,
) -> Option<Watch> {
    let live: Vec<&Watch> = watched
        .iter()
        .filter(|watch| watch.track_sid(voice).is_some())
        .collect();
    let by_key = |key: Option<&String>| {
        let key = key?;
        live.iter().find(|watch| &watch.tile_key() == key).copied()
    };
    if let Some(view) = view {
        let own = by_key(view.fill.as_ref())
            .or_else(|| by_key(view.spotlit.as_ref()).filter(|_| view.mode == StageMode::Spotlight))
            .or_else(|| by_key(view.pinned.as_ref()).filter(|_| view.mode == StageMode::Sidebar))
            .or_else(|| by_key(view.opened.as_ref()));
        if let Some(own) = own {
            return Some(own.clone());
        }
    }
    let latest = |kind| {
        live.iter()
            .filter(|watch| watch.kind == kind)
            .max_by_key(|watch| watched_at.get(**watch).copied().unwrap_or(0))
            .map(|watch| (*watch).clone())
    };
    latest(StreamKind::Screen).or_else(|| latest(StreamKind::Camera))
}

/// The saved placement, or the default one.
pub(super) fn stored_place(stored: Option<&StoredCallCard>) -> CardPlace {
    let Some(stored) = stored else {
        return CardPlace::default();
    };
    CardPlace {
        corner: CardCorner::from_key(&stored.corner).unwrap_or_default(),
        width: if stored.width.is_finite() && stored.width > 0. {
            stored.width
        } else {
            CardPlace::default().width
        },
        minimised: stored.minimised,
    }
}

/// What the settings file keeps of a placement ([`stored_place`] reads it back).
pub(super) fn stored_card(place: &CardPlace) -> StoredCallCard {
    StoredCallCard {
        corner: place.corner.key().to_owned(),
        width: place.width,
        minimised: place.minimised,
    }
}

/// What screen readers hear when the card first shows: a card, or a pill whose picture is hidden.
fn card_announcement(label: &str, minimised: bool) -> String {
    if minimised {
        format!(
            "{label} is minimized to a pill. The picture is hidden. Tab to it and press Enter to show it"
        )
    } else {
        format!("{label} plays in a card. Tab to it to move it")
    }
}

/// Unmute's volume: what Mute took, or 100.
pub(super) fn unmuted_volume(muted_from: Option<u32>) -> u32 {
    muted_from.filter(|percent| *percent > 0).unwrap_or(100)
}

impl Calls {
    fn watched_list(&self) -> Vec<Watch> {
        self.watched.iter().cloned().collect()
    }
}

impl AppRoot {
    /// The stream the card plays now, if a card shows (see the module docs).
    pub(super) fn card_watch(
        &self,
        model: &VoiceStageModel,
        stage_shown: bool,
        window: &Window,
        cx: &App,
    ) -> Option<Watch> {
        if stage_shown || WidthRange::current(window).is_phone() {
            return None;
        }
        let voice = &model.voice;
        voice.room.as_ref()?;
        if !matches!(
            voice.status,
            VoiceStatus::Connected | VoiceStatus::Reconnecting
        ) {
            return None;
        }
        let size = window.viewport_size();
        max_width((f32::from(size.width), f32::from(size.height)))?;
        let view = self
            .stage
            .as_ref()
            .map(|stage| stage.read(cx).view().clone());
        pick_stream(
            voice,
            &self.calls.watched_list(),
            &self.calls.watched_at,
            view.as_ref(),
        )
    }

    /// The shell's card slot: the card while it shows.
    pub(in crate::root) fn call_card(
        &mut self,
        stage_shown: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let model = self.stage_model(cx);
        let Some(watch) = self.card_watch(&model, stage_shown, window, cx) else {
            self.card_hidden(stage_shown, window, cx);
            return None;
        };
        let voice = &model.voice;
        let person = voice
            .participants
            .iter()
            .find(|person| person.identity == watch.identity)?;
        let sid = watch.track_sid(voice)?.to_owned();
        let kind = match watch.kind {
            StreamKind::Screen => TileKind::Screen,
            StreamKind::Camera => TileKind::Camera,
        };
        let audio_muted = (kind == TileKind::Screen && person.screen_share_audio)
            .then_some(person.screen_share_volume_percent == 0);
        let room = semaphore_ui::shell::lounge::call::CallBarModel::from_stage(&model)
            .map(|bar| bar.room)
            .unwrap_or_default();
        let card_model = CallCardModel {
            stream: CardStream {
                sid,
                name: display_name(person).to_owned(),
                kind,
                speaking: person.speaking,
                audio_muted,
            },
            room,
            count: voice.participants.len(),
            reconnecting: voice.status == VoiceStatus::Reconnecting
                || model.reconnect_attempt.is_some(),
            always_show_controls: model.always_show_overlays,
        };
        let place = stored_place(self.settings.get().call_card.as_ref());
        // The bottom-left corner stays above the call slot (the bar and the surface's rows).
        let foot = f32::from(window.viewport_size().height);
        let clear = self
            .calls
            .slot_top
            .get()
            .map(|top| BottomClear::over_call_slot(foot - top))
            .unwrap_or_default();
        let label = card_label(&card_model.stream);
        let card = match &self.calls.card {
            Some((card, _)) => {
                card.update(cx, |card, cx| {
                    card.set_model(card_model, cx);
                    card.set_place(place, cx);
                    card.set_bottom_clear(clear, cx);
                });
                card.clone()
            }
            None => {
                let controller = self.voice.clone()?;
                let keeper = self.calls.surface_demands.clone();
                let demands = Rc::new(move |list: Vec<TileDemand>| {
                    let changed = keeper.borrow_mut().painted(list);
                    if let Some(list) = changed {
                        controller.set_video_demands(list);
                    }
                });
                let frames = self.frames.clone();
                let card = cx.new(|cx| {
                    let mut card = CallCard::new(card_model, place, frames, demands, cx);
                    card.set_bottom_clear(clear, cx);
                    card
                });
                let subscription = cx.subscribe_in(&card, window, Self::on_call_card);
                self.calls.card = Some((card.clone(), subscription));
                card
            }
        };
        if !self.calls.card_shown {
            self.calls.card_shown = true;
            announce(
                card_announcement(&label, place.minimised),
                Politeness::Polite,
                window,
                cx,
            );
        }
        self.ensure_video_redraw(window, cx);
        // The stage asks again for its own when it next shows.
        if let Some(stage) = &self.stage {
            stage.update(cx, |stage, _| stage.forget_demands());
        }
        Some(card.into_any_element())
    }

    /// No card this frame: a drag or hover it had is over, and a card that went away (other than
    /// into the call view, which says so itself) is announced.
    fn card_hidden(&mut self, stage_shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((card, _)) = &self.calls.card {
            card.update(cx, |card, cx| card.reset_transient(cx));
        }
        if std::mem::take(&mut self.calls.card_shown) && !stage_shown {
            announce("The floating card closed", Politeness::Polite, window, cx);
        }
    }

    fn on_call_card(
        &mut self,
        _: &Entity<CallCard>,
        event: &CallCardEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The card is the call's, whichever server is on screen.
        let Some(voice) = self.call_core(cx).map(|core| core.voice()) else {
            return;
        };
        let view = self
            .stage
            .as_ref()
            .map(|stage| stage.read(cx).view().clone());
        let watch = pick_stream(
            &voice,
            &self.calls.watched_list(),
            &self.calls.watched_at,
            view.as_ref(),
        );
        match event {
            CallCardEvent::Placed(place) => {
                let stored = stored_card(place);
                self.update_settings(cx, |settings| settings.call_card = Some(stored));
            }
            CallCardEvent::Open => {
                if let Some(sid) = watch.as_ref().and_then(|watch| watch.track_sid(&voice)) {
                    let sid = sid.to_owned();
                    self.show_call_server(window, cx);
                    self.open_stream_by_track(&sid, cx);
                }
            }
            CallCardEvent::StopWatching => {
                if let Some(watch) = watch {
                    self.set_watching(watch, false, cx);
                }
            }
            CallCardEvent::ToggleMute => {
                if let Some(watch) = watch.filter(|watch| watch.kind == StreamKind::Screen) {
                    self.toggle_share_mute(&voice, &watch.identity, cx);
                    cx.notify();
                }
            }
        }
    }

    /// The card's Mute stream: the share's volume to 0, or back to what it was.
    fn toggle_share_mute(&mut self, voice: &VoiceView, identity: &str, cx: &mut Context<Self>) {
        let Some(person) = voice
            .participants
            .iter()
            .find(|person| person.identity == identity)
        else {
            return;
        };
        let now = person.screen_share_volume_percent;
        if now == 0 {
            let back = unmuted_volume(self.calls.muted_from.remove(identity));
            self.set_screen_share_volume(identity.to_owned(), back, cx);
        } else {
            self.calls.muted_from.insert(identity.to_owned(), now);
            self.set_screen_share_volume(identity.to_owned(), 0, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use semaphore_core::model::{LocalMediaView, ParticipantView, VideoTrackView, VoiceRoom};

    fn track(sid: &str) -> Option<VideoTrackView> {
        Some(VideoTrackView {
            track_sid: sid.into(),
            width: 640,
            height: 480,
        })
    }

    fn person(id: &str, camera: bool, screen: bool) -> ParticipantView {
        ParticipantView {
            identity: id.into(),
            camera: if camera {
                track(&format!("cam-{id}"))
            } else {
                None
            },
            screen_share: if screen {
                track(&format!("scr-{id}"))
            } else {
                None
            },
            ..ParticipantView::default()
        }
    }

    fn voice() -> VoiceView {
        VoiceView {
            room: Some(VoiceRoom::Dm {
                dm_group_id: "d".into(),
            }),
            status: VoiceStatus::Connected,
            participants: vec![
                person("pri", true, true),
                person("aiko", true, true),
                person("gracie", true, false),
            ],
            local: LocalMediaView {
                may_speak: true,
                ..LocalMediaView::default()
            },
            ..VoiceView::default()
        }
    }

    fn cam(id: &str) -> Watch {
        Watch::new(id, StreamKind::Camera)
    }

    fn scr(id: &str) -> Watch {
        Watch::new(id, StreamKind::Screen)
    }

    fn order(watches: &[Watch]) -> BTreeMap<Watch, u64> {
        watches
            .iter()
            .enumerate()
            .map(|(seq, watch)| (watch.clone(), seq as u64 + 1))
            .collect()
    }

    /// The call view's own stream first (filled, spotlit, pinned), else the latest share, else
    /// the latest camera; never one no longer published.
    #[test]
    fn the_card_plays_the_focused_stream_then_the_latest_share_then_a_camera() {
        let voice = voice();
        let watched = vec![cam("gracie"), scr("pri"), scr("aiko"), cam("pri")];
        let at = order(&watched);
        assert_eq!(
            pick_stream(&voice, &watched, &at, None),
            Some(scr("aiko")),
            "the share watched last"
        );
        let mut view = StageView::default();
        view.toggle_spotlight(&cam("gracie").tile_key());
        assert_eq!(
            pick_stream(&voice, &watched, &at, Some(&view)),
            Some(cam("gracie")),
            "spotlit in the call view"
        );
        let mut view = StageView::default();
        view.pin(&scr("pri").tile_key());
        assert_eq!(
            pick_stream(&voice, &watched, &at, Some(&view)),
            Some(scr("pri")),
            "pinned in Sidebar"
        );
        view.set_mode(StageMode::Grid);
        assert_eq!(
            pick_stream(&voice, &watched, &at, Some(&view)),
            Some(scr("aiko")),
            "a pin outside Sidebar doesn't count"
        );
        let mut view = StageView::default();
        view.toggle_spotlight(&cam("ben").tile_key());
        assert_eq!(
            pick_stream(&voice, &watched, &at, Some(&view)),
            Some(scr("aiko")),
            "a spotlit stream that isn't watched doesn't count"
        );
        // Opened from outside while the layout is Grid: nothing is spotlit or pinned, and the card
        // still follows it, but only while it is watched.
        let mut view = StageView::default();
        view.open(&scr("pri").tile_key());
        assert_eq!(view.mode, StageMode::Grid);
        assert_eq!(
            pick_stream(&voice, &watched, &at, Some(&view)),
            Some(scr("pri")),
            "opened in Grid"
        );
        view.toggle_spotlight(&cam("gracie").tile_key());
        assert_eq!(
            pick_stream(&voice, &watched, &at, Some(&view)),
            Some(cam("gracie")),
            "a spotlit stream wins over the one opened"
        );
        let mut view = StageView::default();
        view.open(&cam("ben").tile_key());
        assert_eq!(
            pick_stream(&voice, &watched, &at, Some(&view)),
            Some(scr("aiko")),
            "an opened stream that isn't watched doesn't count"
        );
        let cameras = vec![cam("pri"), cam("gracie")];
        assert_eq!(
            pick_stream(&voice, &cameras, &order(&cameras), None),
            Some(cam("gracie")),
            "no share: the camera watched last"
        );
        let gone = vec![cam("ben")];
        assert_eq!(pick_stream(&voice, &gone, &order(&gone), None), None);
        assert_eq!(pick_stream(&voice, &[], &BTreeMap::new(), None), None);
    }

    #[test]
    fn the_placement_reads_back_or_falls_back_to_the_default() {
        assert_eq!(stored_place(None), CardPlace::default());
        let stored = StoredCallCard {
            corner: "top-left".into(),
            width: 400.,
            minimised: false,
        };
        assert_eq!(
            stored_place(Some(&stored)),
            CardPlace {
                corner: CardCorner::TopLeft,
                width: 400.,
                minimised: false,
            }
        );
        let pill = StoredCallCard {
            minimised: true,
            ..stored.clone()
        };
        assert!(
            stored_place(Some(&pill)).minimised,
            "minimised is remembered"
        );
        let place = CardPlace {
            corner: CardCorner::BottomLeft,
            width: 360.,
            minimised: true,
        };
        assert_eq!(
            stored_place(Some(&stored_card(&place))),
            place,
            "round trip"
        );
        let odd = StoredCallCard {
            corner: "middle".into(),
            width: f32::NAN,
            minimised: false,
        };
        assert_eq!(stored_place(Some(&odd)), CardPlace::default());
        let null = StoredCallCard {
            corner: String::new(),
            width: 0.,
            minimised: false,
        };
        assert_eq!(
            stored_place(Some(&null)),
            CardPlace::default(),
            "a null read back"
        );
    }

    #[test]
    fn a_card_and_a_minimised_pill_are_announced_with_their_own_words() {
        assert_eq!(
            card_announcement("dropbear · Screen", false),
            "dropbear · Screen plays in a card. Tab to it to move it"
        );
        assert_eq!(
            card_announcement("dropbear · Screen", true),
            "dropbear · Screen is minimized to a pill. The picture is hidden. Tab to it and press Enter to show it"
        );
    }

    #[test]
    fn unmute_gives_back_what_mute_took_or_100() {
        assert_eq!(unmuted_volume(Some(140)), 140);
        assert_eq!(unmuted_volume(None), 100);
        assert_eq!(unmuted_volume(Some(0)), 100);
    }

    /// Watch records the order, and a leave forgets it with the watches.
    #[test]
    fn watching_records_the_order_and_a_leave_forgets_it() {
        let mut calls = Calls::default();
        calls.watch(cam("pri"), 0);
        calls.watch(scr("aiko"), 0);
        calls.watch(cam("pri"), 0);
        assert!(calls.watched_at[&cam("pri")] > calls.watched_at[&scr("aiko")]);
        calls.muted_from.insert("aiko".into(), 50);
        calls.on_voice(&VoiceView::default());
        assert!(calls.watched_at.is_empty());
        assert!(calls.muted_from.is_empty());
    }

    /// The card's stream is in the list core receives, and its Stop watching takes it out (so
    /// the video and the share's audio are no longer received).
    #[test]
    fn the_cards_stream_is_in_the_list_core_gets_and_stop_takes_it_out() {
        use semaphore_core::model::{WatchKind, WatchedStream};
        let mut calls = Calls::default();
        calls.watch(scr("aiko"), 0);
        let sent = calls.watched_to_send().expect("sent");
        assert_eq!(
            sent,
            [WatchedStream {
                identity: "aiko".into(),
                kind: WatchKind::Screen,
            }]
        );
        calls.unwatch(&scr("aiko"));
        assert_eq!(calls.watched_to_send(), Some(vec![]), "Stop watching");
        assert!(calls.watched_list().is_empty(), "nothing left for the card");
    }
}
