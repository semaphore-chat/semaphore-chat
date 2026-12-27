//! What the person asked for (mute, deafen, push to talk, devices, watched streams), kept apart from any one room.

use super::*;

/// What the user asked for. Outlives any one `Room`, so a rejoin puts it all back.
#[derive(Default)]
pub(super) struct Wanted {
    pub(super) muted: bool,
    /// `muted` was set by the room (a moderator's mute, or no permission to speak), not by the
    /// user. The user's own mute or unmute clears it.
    pub(super) forced_mute: bool,
    /// Whether the mic was muted when deafen went on, which is what undeafening restores.
    pub(super) muted_before_deafen: bool,
    pub(super) deafened: bool,
    pub(super) ptt_mode: bool,
    pub(super) ptt_pressed: bool,
    pub(super) input_device: Option<String>,
    pub(super) output_device: Option<String>,
    /// The chosen mic isn't plugged in: the call is on the system default until it is back. The
    /// choice itself stays, so its return can be told from a stranger's.
    pub(super) input_gone: bool,
    pub(super) output_gone: bool,
    pub(super) demands: HashMap<String, VideoDemand>,
    /// The streams the user watches: only those are received, besides mics and the soundboard.
    pub(super) watched: Vec<WatchedStream>,
    pub(super) preset: MicPreset,
    /// The call's channel's own bitrate; it wins over the preset's.
    pub(super) channel_kbps: Option<u32>,
    /// A camera's unique id from `cameras()`, or `None` for the first one.
    pub(super) camera_device: Option<String>,
    /// Voice activity's threshold, 0..=100; 0 is no gate. Not applied in push-to-talk mode.
    pub(super) vad_threshold: u8,
    /// The app's OpenH264 setting: whether Cisco's library may encode H.264 screen shares. On by
    /// default, as the settings file is.
    pub(super) openh264: bool,
    /// The Video encoder setting: a stable id from `video_encoder_options()`, or `None` for
    /// Automatic. A screen share tries it first and falls back to the automatic order.
    pub(super) video_encoder: Option<String>,
}

impl Wanted {
    pub(super) fn mic_open(&self) -> bool {
        !self.muted && !self.deafened && (!self.ptt_mode || self.ptt_pressed)
    }

    /// The mute and deafen a call begins with, in place of what the last one left.
    pub(super) fn begin(&mut self, start: MicStart) {
        self.channel_kbps = start.channel_kbps;
        self.deafened = start.deafened;
        self.muted_before_deafen = start.muted;
        self.muted = start.muted || start.deafened;
        self.forced_mute = false;
        // The user's own mute is the stronger one: the room's must not be what lifts it.
        if start.room_muted && !start.muted {
            self.force_mute();
        }
    }

    /// Muted by the room: push to talk lifts it by itself (`release_forced_mute`).
    pub(super) fn force_mute(&mut self) {
        // A mute that is already the user's stays theirs: push to talk must not lift it later.
        let users = if self.deafened {
            self.muted_before_deafen
        } else {
            self.muted
        };
        if !users || self.forced_mute {
            self.forced_mute = true;
        }
        self.muted = true;
        // Undeafening mustn't bring back a mic the server shut.
        self.muted_before_deafen = true;
    }

    /// What the mic is sent at, in bits a second.
    pub(super) fn mic_bitrate(&self) -> u64 {
        voice_bitrate_bps(self.channel_kbps, self.preset.encoding().0)
    }

    /// Whether a tile on screen asked for `track_sid`.
    pub(super) fn shows(&self, track_sid: &str) -> bool {
        self.demands.contains_key(track_sid)
    }

    /// Where a tile shows `track_sid`: the largest size asked for, focused if any demand is.
    pub(super) fn shown_at(&self, track_sid: &str) -> Option<ShownAt> {
        let mut shown: Option<ShownAt> = None;
        for demand in self.demands.values().filter(|d| d.track_sid == track_sid) {
            shown = Some(match shown {
                None => ShownAt {
                    width_px: demand.width_px,
                    height_px: demand.height_px,
                    focused: demand.focused,
                },
                Some(current) => ShownAt {
                    width_px: current.width_px.max(demand.width_px),
                    height_px: current.height_px.max(demand.height_px),
                    focused: current.focused || demand.focused,
                },
            });
        }
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unmute_while_deafened_keeps_the_mic_shut_until_undeafened() {
        let (engine, _reports) = engine();
        engine.set_muted(true);
        engine.set_deafened(true);
        engine.set_muted(false);
        assert!(mic_shut(&engine), "deafened");
        assert!(engine.snapshot().voice.muted);
        engine.set_deafened(false);
        assert!(!mic_shut(&engine), "the unmute counts from here");

        engine.set_deafened(true);
        engine.set_muted(true);
        engine.set_deafened(false);
        assert!(mic_shut(&engine), "muted while deafened stays muted");
    }

    /// Between `start_with` and the end of the call before, nothing opens that call's mic, and no
    /// press is lost.
    #[test]
    fn what_a_call_starts_with_waits_for_the_one_before_and_takes_later_presses() {
        let (engine, _reports) = engine();
        engine.set_muted(true);
        engine.start_with(2, MicStart::default());
        engine.set_muted(false);
        engine.set_deafened(false);
        assert!(mic_shut(&engine), "the old call's mic stays shut");
        engine.inner.begin_call(1);
        assert!(mic_shut(&engine), "another call's join");
        engine.inner.begin_call(2);
        assert!(!mic_shut(&engine));

        engine.start_with(3, MicStart::default());
        engine.set_muted(true);
        assert!(mic_shut(&engine), "a mute shuts at once");
        engine.inner.begin_call(3);
        assert!(mic_shut(&engine), "and is not overwritten");

        engine.set_muted(false);
        engine.start_with(4, MicStart::default());
        engine.set_deafened(true);
        engine.inner.begin_call(4);
        assert!(mic_shut(&engine));
        assert!(engine.snapshot().voice.deafened);
    }

    #[test]
    fn a_rooms_mute_on_a_deafened_retry_leaves_the_talk_key_working() {
        let (engine, _reports) = engine();
        engine.set_ptt_mode(true);
        let start = MicStart {
            muted: false,
            deafened: true,
            room_muted: true,
            channel_kbps: None,
        };
        engine.start_with(1, start);
        engine.inner.begin_call(1);
        engine.set_deafened(false);
        engine.set_ptt_pressed(true);
        assert!(mic_shut(&engine), "the room's mute holds past undeafening");
        // As the publish of a permitted mic does.
        engine.inner.release_forced_mute();
        engine.set_ptt_pressed(true);
        assert!(!mic_shut(&engine), "the key works");

        // Lifted while still deafened, too.
        engine.start_with(2, start);
        engine.inner.begin_call(2);
        engine.inner.release_forced_mute();
        assert!(mic_shut(&engine), "deafened");
        engine.set_deafened(false);
        engine.set_ptt_pressed(true);
        assert!(!mic_shut(&engine), "the key works");
    }

    #[test]
    fn a_channels_bitrate_is_the_calls_and_wins_over_the_preset() {
        let (engine, _reports) = engine();
        let at = |kbps| MicStart {
            channel_kbps: kbps,
            ..MicStart::default()
        };
        let sent = || lock(&engine.inner.wanted).mic_bitrate();
        engine.set_mic_preset(MicPreset::Standard);
        engine.start_with(1, at(Some(256)));
        engine.inner.begin_call(1);
        assert_eq!(sent(), 256_000);
        engine.set_channel_bitrate(Some(8));
        assert_eq!(sent(), 8_000);
        engine.set_channel_bitrate(None);
        assert_eq!(sent(), 48_000);
        // A change for the call about to connect goes with it, not with the one up now.
        engine.start_with(2, at(None));
        engine.set_channel_bitrate(Some(64));
        assert_eq!(sent(), 48_000);
        engine.inner.begin_call(2);
        assert_eq!(sent(), 64_000);
        engine.start_with(3, at(None));
        engine.inner.begin_call(3);
        assert_eq!(sent(), 48_000, "a DM's call has none");
    }

    /// Changed to push to talk after a moderator's mute was lifted: the bar's button can't unmute
    /// there, so the room's leftover mute goes. A mute that is the user's, a deafen or a
    /// moderator's stays.
    #[test]
    fn changing_to_push_to_talk_releases_only_a_lifted_mute() {
        let changed_and_pressed = |engine: &LiveKitEngine| {
            engine.set_ptt_mode(true);
            engine.set_ptt_pressed(true);
        };
        let lifted = |engine: &LiveKitEngine| {
            engine.set_server_muted(true);
            engine.set_server_muted(false);
        };

        let (engine1, _reports) = engine();
        lifted(&engine1);
        assert!(mic_shut(&engine1), "on voice activity the user unmutes");
        changed_and_pressed(&engine1);
        assert!(!mic_shut(&engine1), "the key works");

        let (held, _reports) = engine();
        held.set_server_muted(true);
        changed_and_pressed(&held);
        assert!(mic_shut(&held), "a moderator holds it");

        let (own, _reports) = engine();
        own.set_muted(true);
        lifted(&own);
        changed_and_pressed(&own);
        assert!(mic_shut(&own), "the user's own mute");

        let (deaf, _reports) = engine();
        deaf.set_deafened(true);
        lifted(&deaf);
        changed_and_pressed(&deaf);
        assert!(mic_shut(&deaf), "deafened");
        deaf.set_deafened(false);
        assert!(!mic_shut(&deaf), "and then the key works");

        let (muted_then_deaf, _reports) = engine();
        muted_then_deaf.set_muted(true);
        muted_then_deaf.set_deafened(true);
        lifted(&muted_then_deaf);
        changed_and_pressed(&muted_then_deaf);
        muted_then_deaf.set_deafened(false);
        assert!(mic_shut(&muted_then_deaf), "their own mute is back");
    }
}
