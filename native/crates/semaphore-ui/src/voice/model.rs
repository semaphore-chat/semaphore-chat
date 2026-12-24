//! What the voice UI draws and what it can ask for. `VoiceView` is core's; the rest is here because
//! it's the app's (quality and rejoin from the engine, push-to-talk).

use semaphore_core::model::{LocalShare, ParticipantView, VideoTrackView, VoiceStatus, VoiceView};
use std::collections::{BTreeSet, HashMap};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum QualityLevel {
    #[default]
    Unknown,
    Excellent,
    Good,
    Poor,
    Lost,
}

impl QualityLevel {
    /// Bars lit out of three, as `describeConnectionQuality` does on the web.
    pub fn bars(self) -> usize {
        match self {
            Self::Excellent => 3,
            Self::Good => 2,
            Self::Poor | Self::Lost => 1,
            Self::Unknown => 0,
        }
    }

    /// Worth drawing over a tile? Only trouble is: every healthy tile saying so is noise.
    pub fn is_trouble(self) -> bool {
        matches!(self, Self::Poor | Self::Lost)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PttState {
    pub held: bool,
    pub key_label: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VoiceStageModel {
    pub voice: VoiceView,
    pub channel_name: String,
    pub is_dm: bool,
    /// By identity.
    pub quality: HashMap<String, QualityLevel>,
    pub local_quality: QualityLevel,
    /// Which attempt an app-level rejoin is on, when one is running.
    pub reconnect_attempt: Option<u32>,
    pub ptt: Option<PttState>,
    /// Name strips stay up, for touch screens, which never hover, and for review screenshots.
    pub always_show_overlays: bool,
    /// The streams this session chose to receive (Watch), the stage's and the call surface's alike.
    /// Nothing else is drawn or asked for, as on the web (`autoSubscribe: false`).
    pub watched: WatchSet,
    /// The engine's latest numbers (round trip, loss, jitter, what we send), for the bars' panel.
    pub stats: Option<super::connection::CallStats>,
    /// When my community timeout ends, worded in the app's time format ("3:40 PM"), while one
    /// runs: the reason the mic, camera and share give when they can't be used.
    pub timed_out_until: Option<String>,
}

/// Which of someone's streams.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StreamKind {
    Camera,
    Screen,
}

/// One stream someone chose to watch: by person and kind rather than track, as the web keys
/// `watchingCameras` / `watchingScreenShares`, so a rejoin (new tracks, same people) keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Watch {
    pub identity: String,
    pub kind: StreamKind,
}

impl Watch {
    pub fn new(identity: impl Into<String>, kind: StreamKind) -> Self {
        Self {
            identity: identity.into(),
            kind,
        }
    }

    /// The track it is now, if that stream is still published.
    pub fn track_sid<'a>(&self, voice: &'a VoiceView) -> Option<&'a str> {
        let person = voice
            .participants
            .iter()
            .find(|person| person.identity == self.identity)?;
        let track = match self.kind {
            StreamKind::Camera => person.camera.as_ref(),
            StreamKind::Screen => person.screen_share.as_ref(),
        }?;
        Some(&track.track_sid)
    }

    /// Its tile's key in the call view, what the stage's spotlight and pin name.
    pub fn tile_key(&self) -> String {
        stream_key(&self.identity, self.kind)
    }

    /// The watch for a track the view lists, by its sid.
    pub fn of_track(voice: &VoiceView, sid: &str) -> Option<Self> {
        voice.participants.iter().find_map(|person| {
            let is = |track: &Option<VideoTrackView>| {
                track.as_ref().is_some_and(|track| track.track_sid == sid)
            };
            if is(&person.camera) {
                Some(Self::new(&person.identity, StreamKind::Camera))
            } else if is(&person.screen_share) {
                Some(Self::new(&person.identity, StreamKind::Screen))
            } else {
                None
            }
        })
    }
}

pub type WatchSet = BTreeSet<Watch>;

/// Every stream the view lists as published, by person and kind.
pub fn published(voice: &VoiceView) -> WatchSet {
    let mut streams = WatchSet::new();
    for person in &voice.participants {
        if person.camera.is_some() {
            streams.insert(Watch::new(&person.identity, StreamKind::Camera));
        }
        if person.screen_share.is_some() {
            streams.insert(Watch::new(&person.identity, StreamKind::Screen));
        }
    }
    streams
}

/// The web's `TrackUnpublished` (and a participant leaving): a watched stream stops being watched
/// when it goes away between two connected views of the same call. Only an actual disappearance
/// counts, never absence: a full rejoin lists nobody for a moment, then people before their
/// tracks, and their watches must survive it. `before` is what the previous connected view
/// published (`None` across a rejoin, which breaks the chain).
pub fn drop_unpublished(watched: &mut WatchSet, before: Option<&WatchSet>, now: &WatchSet) {
    if let Some(before) = before {
        watched.retain(|watch| !before.contains(watch) || now.contains(watch));
    }
}

/// The call view's layout buttons (the web's `VideoLayoutMode`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StageMode {
    /// Everyone the same size. The default; a share never changes it.
    #[default]
    Grid,
    /// One picture large, the rest in a strip.
    Sidebar,
    /// One picture alone.
    Spotlight,
}

/// Which tiles the call view draws: everyone, or only the people sharing something.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TileFilter {
    /// Every person: an avatar tile for those with no picture. The default.
    #[default]
    Everyone,
    /// Only cameras and screens: no avatar tiles.
    Sharing,
}

/// The call view's two choices that outlive a call: the layout the buttons chose, and who gets a
/// tile. The app keeps them (on the device, once it saves them) and hands them back.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CallViewPrefs {
    pub layout: StageMode,
    pub tiles: TileFilter,
}

/// What the call view shows that is the view's own, not the call's: the layout, which tile is
/// large, the picture filling the window, and which of your own pictures you hid. All of it but
/// `prefs` lasts for the call (the web resets it on leaving, `SetDisconnected`). The transitions
/// are the web's reducer (`VoiceProvider.tsx` `SetLayoutMode`, `TogglePinTile`,
/// `ToggleSpotlightTile`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StageView {
    pub mode: StageMode,
    /// The large tile in Sidebar.
    pub pinned: Option<String>,
    /// The tile alone in Spotlight.
    pub spotlit: Option<String>,
    /// A picture filling the whole window, until Esc.
    pub fill: Option<String>,
    /// Your own camera, hidden: no tile at all, and the toolbar's "Camera hidden" pill.
    pub hide_camera: bool,
    /// Your own screen's preview, hidden the same way ("Screen hidden").
    pub hide_screen: bool,
    /// The last stream opened from outside the call view (the call surface, the floating card), so
    /// the card can keep following it in Grid, where opening sets nothing else.
    pub opened: Option<String>,
    /// What carries over from call to call. Only the layout buttons write `prefs.layout`; a click
    /// on a tile changes `mode` alone.
    pub prefs: CallViewPrefs,
}

impl StageView {
    /// A new call's view: the layout last chosen, nothing pinned, hidden or filling.
    pub fn starting(prefs: CallViewPrefs) -> Self {
        Self {
            mode: prefs.layout,
            prefs,
            ..Self::default()
        }
    }

    pub fn set_mode(&mut self, mode: StageMode) {
        self.mode = mode;
        if mode != StageMode::Spotlight {
            self.spotlit = None;
        }
    }

    /// A layout button: the layout now, and the one the next call starts on.
    pub fn choose_mode(&mut self, mode: StageMode) {
        self.set_mode(mode);
        self.prefs.layout = mode;
    }

    /// A click on a tile in Sidebar's strip: it goes large, or, if it is already, the pin goes
    /// (Sidebar stays, on the first picture).
    pub fn toggle_pin(&mut self, key: &str) {
        if self.pinned.as_deref() == Some(key) {
            self.pinned = None;
        } else {
            self.pinned = Some(key.to_owned());
            self.mode = StageMode::Sidebar;
        }
    }

    /// Watching a stream from Sidebar's strip: it goes large (never toggled off).
    pub fn pin(&mut self, key: &str) {
        self.pinned = Some(key.to_owned());
        self.mode = StageMode::Sidebar;
    }

    /// Opened from outside the call view (the call surface's thumbnail or Watch, the floating
    /// card): in the layout last chosen, never toggled off, and nothing filling the window over
    /// it. Grid shows every picture, so there is nothing more to say; Sidebar makes it the large
    /// one; Spotlight puts it alone.
    pub fn open(&mut self, key: &str) {
        self.fill = None;
        self.opened = Some(key.to_owned());
        self.set_mode(self.prefs.layout);
        match self.prefs.layout {
            StageMode::Grid => {}
            StageMode::Sidebar => self.pinned = Some(key.to_owned()),
            StageMode::Spotlight => self.spotlit = Some(key.to_owned()),
        }
    }

    /// The call surface's "Watching N more": every picture on the grid, nothing filling the
    /// window. Not saved: the next call starts on the layout last chosen.
    pub fn show_all(&mut self) {
        self.set_mode(StageMode::Grid);
        self.fill = None;
    }

    /// A click on a picture in Grid (or the large one): it alone; again, back to the layout last
    /// chosen (Grid, if that is Spotlight).
    pub fn toggle_spotlight(&mut self, key: &str) {
        if self.mode == StageMode::Spotlight && self.spotlit.as_deref() == Some(key) {
            self.spotlit = None;
            self.mode = match self.prefs.layout {
                StageMode::Spotlight => StageMode::Grid,
                layout => layout,
            };
        } else {
            self.spotlit = Some(key.to_owned());
            self.mode = StageMode::Spotlight;
        }
    }
}

impl QualityLevel {
    /// Core's quality, as the bars show it.
    pub fn from_core(quality: semaphore_core::model::ConnectionQuality) -> Self {
        use semaphore_core::model::ConnectionQuality as Core;
        match quality {
            Core::Unknown => Self::Unknown,
            Core::Excellent => Self::Excellent,
            Core::Good => Self::Good,
            Core::Poor => Self::Poor,
            Core::Lost => Self::Lost,
        }
    }
}

/// A tile on screen right now, as the media layer needs it: core's `VideoDemand`, which the app hands
/// straight to `Core::set_video_demands`. Anything unlisted gets paused.
pub type TileDemand = semaphore_core::model::VideoDemand;

/// What the buttons and the renderer ask for. The app implements it over the media engine.
pub trait VoiceController: Send + Sync {
    fn set_muted(&self, muted: bool);
    fn set_deafened(&self, deafened: bool);
    fn leave(&self);
    fn set_video_demands(&self, demands: Vec<TileDemand>);
    fn ptt_pressed(&self, _pressed: bool) {}
    fn open_settings(&self) {}
    /// The narrow bar's "more": what doesn't fit on it. Settings, unless the app has more to offer.
    fn open_more(&self) {
        self.open_settings();
    }
    /// Send the camera, or stop.
    fn set_camera(&self, _on: bool) {}
    /// Share a screen or window (the app chooses how to pick one), or stop the share.
    fn toggle_screen_share(&self) {}
    /// W4: the soundboard's button. `open` is what it should be now.
    fn toggle_soundboard(&self, _open: bool) {}
    /// W4: a sound in the soundboard: `Core::play_sound(sound_id)`.
    fn play_sound(&self, _sound_id: String) {}
    /// W4: Stop under the soundboard: `Core::stop_sound`.
    fn stop_sound(&self) {}
    /// W4: the soundboard's list failed and the user asked again: `Core::retry_failed`.
    fn retry_soundboard(&self) {}
    /// W4: the bar's (or the narrow bar's "more") Capture, shown while the replay buffer records:
    /// the owner opens the capture dialog.
    fn open_capture(&self) {}
    /// B11: the call bar's room name: show the call view (the room's route).
    fn open_call_view(&self) {}
    /// The call bar's "Connection details": open the voice debug panel (never closes it).
    fn open_voice_debug(&self) {}
    /// The solo panel's "Copy link": the app puts the voice channel's web link on the clipboard
    /// and says so.
    fn copy_channel_link(&self) {}
    /// Watch someone's camera or screen (`on`), or stop: the app keeps the one watch list the call
    /// view and the call surface share, and hands it back in [`VoiceStageModel::watched`].
    fn set_watching(&self, _watch: Watch, _on: bool) {}
    /// The volume button on a screen-share tile: the audio of `identity`'s screen share, 0 to 200
    /// percent, kept like the participant menu's slider.
    fn set_screen_share_volume(&self, _identity: String, _percent: u32) {}
    /// W4: a right-click (or long press) on someone's tile, at `position` in the window: the owner
    /// opens a `ParticipantMenu` there.
    fn open_participant_menu(
        &self,
        _identity: String,
        _position: gpui_kit::Point<gpui_kit::Pixels>,
    ) {
    }
    /// The layout buttons or the "only show people sharing" switch changed: the app keeps `prefs`
    /// for the next call.
    fn remember_call_view(&self, _prefs: CallViewPrefs) {}
}

/// What the mic says when the call won't let us speak (the web's `speakBlockedReason`).
pub const CANNOT_SPEAK_REASON: &str = "You can't speak in this channel";
/// What the camera says when the channel doesn't allow video (`videoBlockedReason`).
pub const CANNOT_VIDEO_REASON: &str = "You can't use video in this channel";
/// What the screen share says when the channel doesn't allow it (`shareBlockedReason`).
pub const CANNOT_SHARE_REASON: &str = "You can't share your screen in this channel";

/// The reason all three give during a community timeout, which removes them but keeps listening.
pub fn timed_out_reason(until: &str) -> String {
    format!("Timed out: you can listen until {until}")
}

/// `generic`, or the timeout's reason while one runs: a timeout explains all three.
fn blocked_reason(generic: &str, timed_out_until: Option<&str>) -> String {
    timed_out_until.map_or_else(|| generic.to_owned(), timed_out_reason)
}

/// Why the mic can't be used because the channel won't let us speak.
pub fn speak_blocked_reason(timed_out_until: Option<&str>) -> String {
    blocked_reason(CANNOT_SPEAK_REASON, timed_out_until)
}

/// The call won't let us speak: connected, the room refuses the mic (no SPEAK permission, or a
/// timeout), and no moderator's server mute, which has its own reason and comes first. False
/// while connecting or rejoining, when the engine hasn't reported `may_speak` yet.
pub fn cannot_speak(voice: &VoiceView) -> bool {
    voice.status == VoiceStatus::Connected && !voice.local.may_speak && !voice.server_muted
}

/// W4: why the mic can't be turned on, when it can't: a moderator's server mute first, else the
/// call not letting us speak (no SPEAK permission, or a timeout). Not while connecting or
/// rejoining, when the engine hasn't reported `may_speak` yet.
pub fn mic_blocked_reason(voice: &VoiceView, timed_out_until: Option<&str>) -> Option<String> {
    if voice.server_muted {
        return Some("A moderator muted you".into());
    }
    cannot_speak(voice).then(|| speak_blocked_reason(timed_out_until))
}

/// How a camera or screen button looks, from core's `LocalShare` and the call's permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareLook {
    Off,
    /// Asked for, not yet sent: dimmed and not clickable.
    Starting,
    On,
    /// Clicking retries; the bar says why.
    Failed,
    /// The call doesn't allow it: visible, greyed, not clickable.
    NotAllowed,
}

impl ShareLook {
    pub fn of(share: &LocalShare, allowed: bool) -> Self {
        match share {
            // A share already running stays stoppable even if the permission went away.
            LocalShare::On => Self::On,
            _ if !allowed => Self::NotAllowed,
            LocalShare::Off => Self::Off,
            LocalShare::Starting => Self::Starting,
            LocalShare::Failed { .. } => Self::Failed,
        }
    }

    pub fn clickable(self) -> bool {
        matches!(self, Self::Off | Self::On | Self::Failed)
    }
}

/// The camera button's accessible name.
pub fn camera_label(look: ShareLook) -> &'static str {
    match look {
        ShareLook::Off => "Turn on camera",
        ShareLook::Starting => "Camera starting",
        ShareLook::On => "Turn off camera",
        ShareLook::Failed => "Retry camera",
        ShareLook::NotAllowed => CANNOT_VIDEO_REASON,
    }
}

/// The screen-share button's accessible name.
pub fn screen_label(look: ShareLook) -> &'static str {
    match look {
        ShareLook::Off => "Share screen",
        ShareLook::Starting => "Screen share starting",
        ShareLook::On => "Stop sharing screen",
        ShareLook::Failed => "Retry screen share",
        ShareLook::NotAllowed => CANNOT_SHARE_REASON,
    }
}

/// The camera button's name, with the timeout's reason when that is why it isn't allowed.
pub fn camera_label_for(look: ShareLook, timed_out_until: Option<&str>) -> String {
    match look {
        ShareLook::NotAllowed => blocked_reason(CANNOT_VIDEO_REASON, timed_out_until),
        look => camera_label(look).to_owned(),
    }
}

/// The screen-share button's name, with the timeout's reason when that is why it isn't allowed.
pub fn screen_label_for(look: ShareLook, timed_out_until: Option<&str>) -> String {
    match look {
        ShareLook::NotAllowed => blocked_reason(CANNOT_SHARE_REASON, timed_out_until),
        look => screen_label(look).to_owned(),
    }
}

/// Why the camera or the screen share is off, when it failed: the bar's line at every width.
pub fn bar_failure(model: &VoiceStageModel) -> Option<String> {
    let local = &model.voice.local;
    // While we may not send it, a mute or timeout says more than how it went.
    let silenced = model.voice.server_muted || cannot_speak(&model.voice);
    [
        ("Camera", &local.camera, local.may_camera),
        ("Screen share", &local.screen, local.may_share),
    ]
    .into_iter()
    .find_map(|(what, share, may)| match share {
        LocalShare::Failed { message } if may || !silenced => {
            Some(format!("{what} failed: {message}"))
        }
        _ => None,
    })
}

/// The line under the channel's name: a failure first, then what we're sending.
pub fn bar_subtitle(model: &VoiceStageModel) -> String {
    if let Some(failure) = bar_failure(model) {
        return failure;
    }
    let local = &model.voice.local;
    match (&local.screen, &local.screen_audio) {
        (LocalShare::On, LocalShare::Failed { message }) => {
            return format!("Sharing your screen (audio failed: {message})");
        }
        (LocalShare::On, _) => return "Sharing your screen".into(),
        (LocalShare::Starting, _) => return "Choosing what to share\u{2026}".into(),
        _ => {}
    }
    if model.voice.server_muted {
        return "Muted by a moderator".into();
    }
    // Nobody hears me: the bar says so rather than "Voice Connected".
    if cannot_speak(&model.voice) {
        return speak_blocked_reason(model.timed_out_until.as_deref());
    }
    if model.is_dm {
        "DM Voice Call".into()
    } else {
        "Voice Connected".into()
    }
}

/// For stories: every button does nothing.
#[derive(Default)]
pub struct NoController;

impl VoiceController for NoController {
    fn set_muted(&self, _: bool) {}
    fn set_deafened(&self, _: bool) {}
    fn leave(&self) {}
    fn set_video_demands(&self, _: Vec<TileDemand>) {}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TileContent {
    Avatar,
    Camera(VideoTrackView),
    Screen(VideoTrackView),
    /// A stream not received: someone's you haven't watched ("Watch …"), or your own you hid
    /// ("Show your …"). Never drawn as video, never asked for.
    Placeholder(StreamKind),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tile {
    pub key: String,
    pub participant: ParticipantView,
    pub content: TileContent,
}

impl Tile {
    pub fn track_sid(&self) -> Option<&str> {
        match &self.content {
            TileContent::Avatar | TileContent::Placeholder(_) => None,
            TileContent::Camera(track) | TileContent::Screen(track) => Some(&track.track_sid),
        }
    }

    pub fn is_screen(&self) -> bool {
        matches!(self.content, TileContent::Screen(_))
    }

    /// A picture or an avatar: what the large and alone layouts may show (the web's
    /// `watchedTiles`, placeholders left out).
    pub fn is_shown(&self) -> bool {
        !matches!(self.content, TileContent::Placeholder(_))
    }

    /// The stream this tile is, watched or not.
    pub fn stream(&self) -> Option<StreamKind> {
        match &self.content {
            TileContent::Avatar => None,
            TileContent::Camera(_) => Some(StreamKind::Camera),
            TileContent::Screen(_) => Some(StreamKind::Screen),
            TileContent::Placeholder(kind) => Some(*kind),
        }
    }

    pub fn watch(&self) -> Option<Watch> {
        Some(Watch::new(&self.participant.identity, self.stream()?))
    }
}

/// The key of someone's tile for a stream, the same whether it's watched or not, so a pin or the
/// rig's id survives Watch.
pub(super) fn stream_key(identity: &str, kind: StreamKind) -> String {
    match kind {
        StreamKind::Camera => format!("{identity}-camera"),
        StreamKind::Screen => format!("{identity}-screen"),
    }
}

/// One tile per stream, and an avatar for anyone with none, in the order the view lists people.
/// Someone else's stream is a picture only while watched. Your own camera, once you hid it, is left
/// out altogether (no avatar in its place either): only the toolbar's pill brings it back. A hidden
/// screen goes the same way, but with your camera off you are still your avatar.
pub fn build_tiles(voice: &VoiceView, watched: &WatchSet, view: &StageView) -> Vec<Tile> {
    let mut tiles = Vec::new();
    for participant in &voice.participants {
        let before = tiles.len();
        let hid_camera = participant.is_self && view.hide_camera && participant.camera.is_some();
        let hid_screen =
            participant.is_self && view.hide_screen && participant.screen_share.is_some();
        let streams = [
            (StreamKind::Camera, &participant.camera),
            (StreamKind::Screen, &participant.screen_share),
        ];
        for (kind, track) in streams {
            let Some(track) = track else { continue };
            if (kind == StreamKind::Camera && hid_camera)
                || (kind == StreamKind::Screen && hid_screen)
            {
                continue;
            }
            let shown =
                participant.is_self || watched.contains(&Watch::new(&participant.identity, kind));
            let content = match (shown, kind) {
                (false, _) => TileContent::Placeholder(kind),
                (true, StreamKind::Camera) => TileContent::Camera(track.clone()),
                (true, StreamKind::Screen) => TileContent::Screen(track.clone()),
            };
            tiles.push(Tile {
                key: stream_key(&participant.identity, kind),
                participant: participant.clone(),
                content,
            });
        }
        if tiles.len() == before && !hid_camera {
            tiles.push(Tile {
                key: format!("{}-avatar", participant.identity),
                participant: participant.clone(),
                content: TileContent::Avatar,
            });
        }
    }
    tiles
}

/// Who gets a tile. `Sharing` drops the avatar tiles; the "Watch" placeholders stay, or you could
/// not find a stream to watch. When that leaves nothing (nobody shares), everyone shows. Run it
/// right after [`build_tiles`], before the layout, the columns and the phone's compact list.
pub fn filter_tiles(tiles: Vec<Tile>, filter: TileFilter) -> Vec<Tile> {
    if filter == TileFilter::Everyone {
        return tiles;
    }
    let sharing: Vec<Tile> = tiles
        .iter()
        .filter(|tile| tile.content != TileContent::Avatar)
        .cloned()
        .collect();
    if sharing.is_empty() { tiles } else { sharing }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageLayout {
    /// Nobody to show.
    Empty,
    /// Alone with nothing shared: says so, with your own tile in the corner.
    Solo,
    Grid,
    /// One tile large, the rest (placeholders too) in a strip.
    Sidebar {
        main: String,
    },
    /// One tile alone.
    Spotlight {
        main: String,
    },
}

/// [`choose_layout`], except that you alone and not sharing a screen are Solo ("You're the only
/// one here", your own tile in the corner if you have one) rather than a lone tile or an empty
/// stage. It is decided by who is in the call, not by how many tiles there are: with the filter on,
/// your camera can be the only tile of a call of four.
pub fn stage_layout(voice: &VoiceView, tiles: &[Tile], view: &StageView) -> StageLayout {
    let alone = matches!(voice.participants.as_slice(), [me] if me.is_self);
    if alone && !tiles.iter().any(Tile::is_screen) {
        StageLayout::Solo
    } else {
        choose_layout(tiles, view)
    }
}

/// Which tile is large when nothing was chosen: someone else's screen, then their camera, then
/// their avatar, then your own camera or avatar, and your own screen last. The first of its kind.
fn default_main(tiles: &[Tile]) -> Option<&Tile> {
    let rank = |tile: &&Tile| match (tile.participant.is_self, tile.is_screen()) {
        (false, true) => 0,
        (false, false) if tile.stream().is_some() => 1,
        (false, false) => 2,
        (true, false) => 3,
        (true, true) => 4,
    };
    tiles.iter().filter(|tile| tile.is_shown()).min_by_key(rank)
}

/// The web's layout choice (`VideoTiles.tsx`): the mode the buttons chose, never one a share
/// forces. Sidebar and Spotlight show the chosen tile, else [`default_main`] (a placeholder never
/// goes large), else fall back to Grid.
pub fn choose_layout(tiles: &[Tile], view: &StageView) -> StageLayout {
    if tiles.is_empty() {
        return StageLayout::Empty;
    }
    let main = |chosen: Option<&str>| {
        chosen
            .and_then(|key| {
                tiles
                    .iter()
                    .filter(|tile| tile.is_shown())
                    .find(|tile| tile.key == key)
            })
            .or_else(|| default_main(tiles))
            .map(|tile| tile.key.clone())
    };
    match view.mode {
        StageMode::Grid => StageLayout::Grid,
        StageMode::Sidebar => main(view.pinned.as_deref())
            .map_or(StageLayout::Grid, |main| StageLayout::Sidebar { main }),
        StageMode::Spotlight => main(view.spotlit.as_deref())
            .map_or(StageLayout::Grid, |main| StageLayout::Spotlight { main }),
    }
}

/// The web's `getGridCols`, with its phone branch.
pub fn grid_columns(tile_count: usize, narrow: bool, portrait: bool) -> usize {
    if narrow {
        return match tile_count {
            0 | 1 => 1,
            2..=4 if portrait => 1,
            _ => 2,
        };
    }
    match tile_count {
        0 | 1 => 1,
        2..=4 => 2,
        5..=9 => 3,
        _ => 4,
    }
}

/// `stringToColor` from the web client, so a person is the same hue on both.
pub fn tile_hue(identity: &str) -> f32 {
    // JS: `hash = c + ((hash << 5) - hash)`. `<<` truncates to 32 bits; the rest stays a double.
    let mut hash: i64 = 0;
    for unit in identity.encode_utf16() {
        let shifted = i64::from((hash as i32).wrapping_shl(5));
        hash = i64::from(unit) + shifted - hash;
    }
    (hash.unsigned_abs() % 360) as f32
}

pub fn initial(name: &str) -> String {
    name.chars()
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default()
}

pub fn display_name(participant: &ParticipantView) -> &str {
    participant
        .user
        .display_name
        .as_deref()
        .unwrap_or(&participant.user.username)
}

#[cfg(test)]
mod tests {
    use super::*;
    use semaphore_core::model::{LocalMediaView, UserView};

    fn person(id: &str, is_self: bool) -> ParticipantView {
        ParticipantView {
            identity: id.into(),
            user: UserView {
                id: id.into(),
                username: id.into(),
                display_name: None,
                avatar_file_id: None,
            },
            is_self,
            ..Default::default()
        }
    }

    fn track(sid: &str) -> VideoTrackView {
        VideoTrackView {
            track_sid: sid.into(),
            width: 1280,
            height: 720,
        }
    }

    fn watch(id: &str, kind: StreamKind) -> Watch {
        Watch::new(id, kind)
    }

    fn keys(tiles: &[Tile]) -> Vec<(&str, bool)> {
        tiles
            .iter()
            .map(|tile| (tile.key.as_str(), tile.is_shown()))
            .collect()
    }

    #[test]
    fn a_camera_and_a_share_are_two_tiles_and_no_stream_is_an_avatar() {
        let mut a = person("a", true);
        a.camera = Some(track("cam"));
        a.screen_share = Some(track("scr"));
        let voice = VoiceView {
            participants: vec![a, person("b", false)],
            ..Default::default()
        };
        let tiles = build_tiles(&voice, &WatchSet::new(), &StageView::default());
        let keys: Vec<_> = tiles.iter().map(|t| t.key.as_str()).collect();
        assert_eq!(keys, ["a-camera", "a-screen", "b-avatar"]);
        assert_eq!(tiles[1].track_sid(), Some("scr"));
        assert_eq!(tiles[2].track_sid(), None);
    }

    /// The web's `autoSubscribe: false`: cameras and screens alike wait for Watch.
    #[test]
    fn someone_elses_streams_are_placeholders_until_watched() {
        let mut b = person("b", false);
        b.camera = Some(track("cam-b"));
        b.screen_share = Some(track("scr-b"));
        let voice = VoiceView {
            participants: vec![person("me", true), b],
            ..Default::default()
        };
        let view = StageView::default();
        let none = build_tiles(&voice, &WatchSet::new(), &view);
        assert_eq!(
            keys(&none),
            [
                ("me-avatar", true),
                ("b-camera", false),
                ("b-screen", false)
            ]
        );
        assert!(
            none.iter()
                .all(|tile| tile.key == "me-avatar" || tile.track_sid().is_none())
        );
        let watched = WatchSet::from([watch("b", StreamKind::Screen)]);
        let some = build_tiles(&voice, &watched, &view);
        assert_eq!(
            keys(&some),
            [("me-avatar", true), ("b-camera", false), ("b-screen", true)]
        );
        assert_eq!(some[2].track_sid(), Some("scr-b"));
    }

    #[test]
    fn your_own_hidden_camera_leaves_the_grid() {
        let mut me = person("me", true);
        me.camera = Some(track("cam"));
        let voice = VoiceView {
            participants: vec![me, person("b", false)],
            ..Default::default()
        };
        let view = StageView {
            hide_camera: true,
            ..Default::default()
        };
        let tiles = build_tiles(&voice, &WatchSet::new(), &view);
        assert_eq!(keys(&tiles), [("b-avatar", true)], "no camera, no avatar");
        // Hidden with no camera on: nothing to hide, so you are your avatar as ever.
        let mut voice = voice;
        voice.participants[0].camera = None;
        let tiles = build_tiles(&voice, &WatchSet::new(), &view);
        assert_eq!(keys(&tiles), [("me-avatar", true), ("b-avatar", true)]);
    }

    #[test]
    fn alone_with_your_camera_hidden_is_still_solo() {
        let mut me = person("me", true);
        me.camera = Some(track("cam"));
        let voice = VoiceView {
            participants: vec![me],
            ..Default::default()
        };
        let view = StageView {
            hide_camera: true,
            ..Default::default()
        };
        let tiles = build_tiles(&voice, &WatchSet::new(), &view);
        assert!(tiles.is_empty());
        assert_eq!(stage_layout(&voice, &tiles, &view), StageLayout::Solo);
        // Nobody at all is still empty.
        assert_eq!(
            stage_layout(&VoiceView::default(), &[], &view),
            StageLayout::Empty
        );
    }

    #[test]
    fn a_watch_follows_the_person_not_the_track() {
        let mut b = person("b", false);
        b.screen_share = Some(track("scr-1"));
        let mut voice = VoiceView {
            participants: vec![b],
            ..Default::default()
        };
        let w = watch("b", StreamKind::Screen);
        assert_eq!(Watch::of_track(&voice, "scr-1"), Some(w.clone()));
        voice.participants[0].screen_share = Some(track("scr-2"));
        assert_eq!(w.track_sid(&voice), Some("scr-2"), "a rejoin's new track");
    }

    /// Only a stream that goes away between two connected views stops being watched; a rejoin's
    /// empty and half-filled views in between never drop anything.
    #[test]
    fn only_an_unpublish_drops_a_watch() {
        let mut b = person("b", false);
        b.screen_share = Some(track("scr"));
        b.camera = Some(track("cam"));
        let full = VoiceView {
            participants: vec![b.clone()],
            ..Default::default()
        };
        let both = WatchSet::from([
            watch("b", StreamKind::Screen),
            watch("b", StreamKind::Camera),
        ]);
        // A rejoin: nobody, then b without tracks yet, then b with them.
        let empty = VoiceView::default();
        let mut bare = full.clone();
        bare.participants[0].screen_share = None;
        bare.participants[0].camera = None;
        let mut watched = both.clone();
        let mut before = None;
        for view in [&empty, &bare, &full] {
            let now = published(view);
            drop_unpublished(&mut watched, before.as_ref(), &now);
            before = Some(now);
        }
        assert_eq!(watched, both, "the rejoin kept every watch");
        // b stops sharing.
        let mut stopped = full.clone();
        stopped.participants[0].screen_share = None;
        drop_unpublished(&mut watched, before.as_ref(), &published(&stopped));
        assert_eq!(watched, WatchSet::from([watch("b", StreamKind::Camera)]));
    }

    fn sharing_call() -> Vec<Tile> {
        let mut sharer = person("b", false);
        sharer.screen_share = Some(track("scr"));
        let mut c = person("c", false);
        c.camera = Some(track("cam-c"));
        let voice = VoiceView {
            participants: vec![person("me", true), sharer, c],
            ..Default::default()
        };
        build_tiles(
            &voice,
            &WatchSet::from([watch("b", StreamKind::Screen)]),
            &StageView::default(),
        )
    }

    #[test]
    fn layouts_follow_the_buttons_not_the_shares() {
        assert_eq!(
            choose_layout(&[], &StageView::default()),
            StageLayout::Empty
        );
        let alone = VoiceView {
            participants: vec![person("me", true)],
            ..Default::default()
        };
        let solo = build_tiles(&alone, &WatchSet::new(), &StageView::default());
        assert_eq!(
            stage_layout(&alone, &solo, &StageView::default()),
            StageLayout::Solo
        );

        let tiles = sharing_call();
        assert_eq!(
            choose_layout(&tiles, &StageView::default()),
            StageLayout::Grid,
            "a watched share doesn't take over"
        );
        let mut view = StageView::default();
        view.set_mode(StageMode::Sidebar);
        assert_eq!(
            choose_layout(&tiles, &view),
            StageLayout::Sidebar {
                main: "b-screen".into()
            },
            "nothing pinned: someone else's screen first"
        );
        view.toggle_pin("b-screen");
        assert_eq!(
            choose_layout(&tiles, &view),
            StageLayout::Sidebar {
                main: "b-screen".into()
            }
        );
        view.pinned = Some("c-camera".into());
        assert_eq!(
            choose_layout(&tiles, &view),
            StageLayout::Sidebar {
                main: "b-screen".into()
            },
            "a placeholder never goes large"
        );
        view.pinned = Some("someone-who-left".into());
        assert_eq!(
            choose_layout(&tiles, &view),
            StageLayout::Sidebar {
                main: "b-screen".into()
            },
            "a stale pin falls back"
        );
        view.toggle_spotlight("b-screen");
        assert_eq!(
            choose_layout(&tiles, &view),
            StageLayout::Spotlight {
                main: "b-screen".into()
            }
        );
    }

    #[test]
    fn nothing_shown_falls_back_to_the_grid() {
        let mut b = person("b", false);
        b.screen_share = Some(track("scr"));
        let mut c = person("c", false);
        c.camera = Some(track("cam"));
        let tiles = build_tiles(
            &VoiceView {
                participants: vec![b, c],
                ..Default::default()
            },
            &WatchSet::new(),
            &StageView::default(),
        );
        for mode in [StageMode::Sidebar, StageMode::Spotlight] {
            let mut view = StageView::default();
            view.set_mode(mode);
            assert_eq!(choose_layout(&tiles, &view), StageLayout::Grid);
        }
    }

    /// `VoiceProvider.tsx`'s reducer, case by case.
    #[test]
    fn the_view_moves_as_the_webs_reducer() {
        let mut view = StageView::default();
        assert_eq!(view.mode, StageMode::Grid);
        view.toggle_spotlight("a");
        assert_eq!(
            (view.mode, view.spotlit.as_deref()),
            (StageMode::Spotlight, Some("a"))
        );
        view.toggle_spotlight("b");
        assert_eq!(
            (view.mode, view.spotlit.as_deref()),
            (StageMode::Spotlight, Some("b"))
        );
        view.toggle_spotlight("b");
        assert_eq!(
            (view.mode, view.spotlit.as_deref()),
            (StageMode::Grid, None)
        );

        view.toggle_pin("a");
        assert_eq!(
            (view.mode, view.pinned.as_deref()),
            (StageMode::Sidebar, Some("a"))
        );
        view.toggle_pin("a");
        assert_eq!(
            (view.mode, view.pinned.as_deref()),
            (StageMode::Sidebar, None),
            "unpinning stays in Sidebar"
        );
        view.pin("c");
        view.pin("c");
        assert_eq!(
            view.pinned.as_deref(),
            Some("c"),
            "watch-and-pin never unpins"
        );

        view.toggle_spotlight("a");
        view.set_mode(StageMode::Sidebar);
        assert_eq!(view.spotlit, None, "leaving Spotlight forgets it");
        assert_eq!(view.pinned.as_deref(), Some("c"), "the pin stays");
        view.set_mode(StageMode::Spotlight);
        assert_eq!(view.mode, StageMode::Spotlight);
    }

    /// The call surface's thumbnail, Watch and the floating card open a stream in the layout last
    /// chosen, however often, over any fill; tile clicks never change that choice.
    #[test]
    fn opening_a_stream_follows_the_layout_last_chosen() {
        let watch = Watch::new("pri", StreamKind::Screen);
        assert_eq!(watch.tile_key(), "pri-screen");
        let fresh = |layout| StageView {
            fill: Some("ben-camera".into()),
            pinned: Some("ben-camera".into()),
            ..StageView::starting(CallViewPrefs {
                layout,
                ..Default::default()
            })
        };
        // Grid: every picture, nothing filling the window.
        let mut view = fresh(StageMode::Grid);
        view.open(&watch.tile_key());
        assert_eq!(
            (view.mode, view.spotlit.as_deref(), view.fill.as_deref()),
            (StageMode::Grid, None, None)
        );
        assert_eq!(view.pinned.as_deref(), Some("ben-camera"), "the pin stays");
        // Sidebar: it goes large, again and again.
        let mut view = fresh(StageMode::Sidebar);
        view.open(&watch.tile_key());
        view.open(&watch.tile_key());
        assert_eq!(
            (view.mode, view.pinned.as_deref(), view.fill.as_deref()),
            (StageMode::Sidebar, Some("pri-screen"), None)
        );
        // Spotlight: alone, never toggled off.
        let mut view = fresh(StageMode::Spotlight);
        view.open(&watch.tile_key());
        view.open(&watch.tile_key());
        assert_eq!(
            (view.mode, view.spotlit.as_deref(), view.fill.as_deref()),
            (StageMode::Spotlight, Some("pri-screen"), None)
        );
        assert_eq!(view.pinned.as_deref(), Some("ben-camera"), "the pin stays");
        // Opened from a view a click had moved: the layout last chosen again.
        let mut view = fresh(StageMode::Grid);
        view.toggle_spotlight("x");
        view.open("y");
        assert_eq!(view.mode, StageMode::Grid);
        assert_eq!(view.spotlit, None);
        view.show_all();
        assert_eq!(
            (view.mode, view.spotlit.as_deref(), view.fill.as_deref()),
            (StageMode::Grid, None, None),
            "Watching N more: every watched picture on the grid"
        );
        assert_eq!(view.prefs.layout, StageMode::Grid);
    }

    /// Only the three layout buttons write the saved layout; a click on a tile, a pin and
    /// "Watching N more" move the view for now and leave it alone.
    #[test]
    fn only_the_layout_buttons_change_the_saved_layout() {
        let mut view = StageView::default();
        view.toggle_spotlight("a");
        view.toggle_pin("b");
        view.pin("c");
        view.show_all();
        assert_eq!(view.prefs, CallViewPrefs::default());
        view.choose_mode(StageMode::Sidebar);
        assert_eq!(
            (view.mode, view.prefs.layout),
            (StageMode::Sidebar, StageMode::Sidebar)
        );
        // A click spotlights; the next click goes back to Sidebar, the layout chosen.
        view.toggle_spotlight("a");
        assert_eq!(view.mode, StageMode::Spotlight);
        assert_eq!(
            view.prefs.layout,
            StageMode::Sidebar,
            "a click doesn't save"
        );
        view.toggle_spotlight("a");
        assert_eq!(view.mode, StageMode::Sidebar);
        // Spotlight chosen: un-spotlighting falls back to Grid.
        view.choose_mode(StageMode::Spotlight);
        view.toggle_spotlight("a");
        view.toggle_spotlight("a");
        assert_eq!(view.mode, StageMode::Grid);
        assert_eq!(view.prefs.layout, StageMode::Spotlight);
        // The next call starts on what was chosen, with nothing else carried over.
        let next = StageView::starting(view.prefs);
        assert_eq!(next.mode, StageMode::Spotlight);
        assert_eq!((next.pinned, next.spotlit, next.fill), (None, None, None));
        assert!(!next.hide_camera && !next.hide_screen);
    }

    fn call_of_four() -> (VoiceView, WatchSet) {
        let mut me = person("me", true);
        me.camera = Some(track("cam-me"));
        let mut b = person("b", false);
        b.screen_share = Some(track("scr-b"));
        let mut c = person("c", false);
        c.camera = Some(track("cam-c"));
        let voice = VoiceView {
            participants: vec![me, b, c, person("d", false)],
            ..Default::default()
        };
        let watched = WatchSet::from([
            watch("b", StreamKind::Screen),
            watch("c", StreamKind::Camera),
        ]);
        (voice, watched)
    }

    #[test]
    fn the_sharing_filter_drops_avatars_only() {
        let (voice, watched) = call_of_four();
        let all = build_tiles(&voice, &watched, &StageView::default());
        assert_eq!(
            keys(&all),
            [
                ("me-camera", true),
                ("b-screen", true),
                ("c-camera", true),
                ("d-avatar", true)
            ]
        );
        assert_eq!(filter_tiles(all.clone(), TileFilter::Everyone), all);
        let sharing = filter_tiles(all, TileFilter::Sharing);
        let names: Vec<_> = sharing.iter().map(|tile| tile.key.as_str()).collect();
        assert_eq!(names, ["me-camera", "b-screen", "c-camera"]);
        // Streams not watched yet are "Watch" tiles, which stay: or they couldn't be found.
        let unwatched = filter_tiles(
            build_tiles(&voice, &WatchSet::new(), &StageView::default()),
            TileFilter::Sharing,
        );
        assert_eq!(
            keys(&unwatched),
            [
                ("me-camera", true),
                ("b-screen", false),
                ("c-camera", false)
            ]
        );
    }

    #[test]
    fn nobody_sharing_shows_everyone() {
        let voice = VoiceView {
            participants: vec![person("me", true), person("b", false), person("c", false)],
            ..Default::default()
        };
        let all = build_tiles(&voice, &WatchSet::new(), &StageView::default());
        assert_eq!(filter_tiles(all.clone(), TileFilter::Sharing), all);
        assert!(filter_tiles(vec![], TileFilter::Sharing).is_empty());
    }

    /// Your camera alone on the stage in a call of four is a grid with one tile, not "You're the
    /// only one here".
    #[test]
    fn the_filter_never_makes_a_crowd_solo() {
        let mut me = person("me", true);
        me.camera = Some(track("cam-me"));
        let voice = VoiceView {
            participants: vec![
                me,
                person("b", false),
                person("c", false),
                person("d", false),
            ],
            ..Default::default()
        };
        let view = StageView::default();
        let tiles = filter_tiles(
            build_tiles(&voice, &WatchSet::new(), &view),
            TileFilter::Sharing,
        );
        assert_eq!(keys(&tiles), [("me-camera", true)]);
        assert_eq!(stage_layout(&voice, &tiles, &view), StageLayout::Grid);
        // Actually alone: still Solo, with or without a camera, and a screen of yours is a tile.
        let mut alone = voice.clone();
        alone.participants.truncate(1);
        let tiles = build_tiles(&alone, &WatchSet::new(), &view);
        assert_eq!(stage_layout(&alone, &tiles, &view), StageLayout::Solo);
        alone.participants[0].screen_share = Some(track("scr-me"));
        let tiles = build_tiles(&alone, &WatchSet::new(), &view);
        assert_eq!(stage_layout(&alone, &tiles, &view), StageLayout::Grid);
    }

    /// Your own screen is a tile like any other, and hiding it is separate from hiding the camera.
    #[test]
    fn your_screen_and_camera_hide_separately() {
        let mut me = person("me", true);
        me.camera = Some(track("cam"));
        me.screen_share = Some(track("scr"));
        let voice = VoiceView {
            participants: vec![me, person("b", false)],
            ..Default::default()
        };
        let build = |hide_camera, hide_screen| {
            let view = StageView {
                hide_camera,
                hide_screen,
                ..Default::default()
            };
            let tiles = build_tiles(&voice, &WatchSet::new(), &view);
            tiles.into_iter().map(|tile| tile.key).collect::<Vec<_>>()
        };
        assert_eq!(build(false, false), ["me-camera", "me-screen", "b-avatar"]);
        assert_eq!(build(true, false), ["me-screen", "b-avatar"]);
        assert_eq!(build(false, true), ["me-camera", "b-avatar"]);
        assert_eq!(
            build(true, true),
            ["b-avatar"],
            "both hidden: no avatar either"
        );
        // A hidden screen with the camera off leaves your avatar.
        let mut voice = voice;
        voice.participants[0].camera = None;
        let view = StageView {
            hide_screen: true,
            ..Default::default()
        };
        let tiles = build_tiles(&voice, &WatchSet::new(), &view);
        assert_eq!(keys(&tiles), [("me-avatar", true), ("b-avatar", true)]);
    }

    /// Nothing chosen: someone else's screen, their camera, their avatar, then you, and your own
    /// screen last.
    #[test]
    fn the_default_large_tile_is_someone_elses_before_yours() {
        let main = |people: Vec<ParticipantView>, watched: WatchSet| {
            let voice = VoiceView {
                participants: people,
                ..Default::default()
            };
            let tiles = build_tiles(&voice, &watched, &StageView::default());
            let view = StageView {
                mode: StageMode::Sidebar,
                ..Default::default()
            };
            match choose_layout(&tiles, &view) {
                StageLayout::Sidebar { main } => main,
                other => panic!("{other:?}"),
            }
        };
        let mut me = person("me", true);
        me.camera = Some(track("cam-me"));
        me.screen_share = Some(track("scr-me"));
        let mut cam = person("c", false);
        cam.camera = Some(track("cam-c"));
        let mut scr = person("s", false);
        scr.screen_share = Some(track("scr-s"));
        let both = WatchSet::from([
            watch("c", StreamKind::Camera),
            watch("s", StreamKind::Screen),
        ]);
        let people = vec![me.clone(), person("a", false), cam.clone(), scr.clone()];
        assert_eq!(main(people.clone(), both.clone()), "s-screen");
        let people = vec![me.clone(), person("a", false), cam.clone()];
        assert_eq!(main(people, both.clone()), "c-camera");
        assert_eq!(
            main(vec![me.clone(), person("a", false)], both.clone()),
            "a-avatar"
        );
        assert_eq!(main(vec![me.clone()], both.clone()), "me-camera");
        me.camera = None;
        assert_eq!(main(vec![me], both), "me-screen");
    }

    #[test]
    fn columns_match_the_web_thresholds() {
        let desktop: Vec<_> = [1, 2, 4, 5, 9, 10, 25]
            .iter()
            .map(|n| grid_columns(*n, false, false))
            .collect();
        assert_eq!(desktop, [1, 2, 2, 3, 3, 4, 4]);
        assert_eq!(grid_columns(4, true, true), 1);
        assert_eq!(grid_columns(4, true, false), 2);
        assert_eq!(grid_columns(5, true, true), 2);
    }

    /// Expected values are the web client's `stringToColor` loop run with JS's number semantics
    /// (`<<` truncating to 32 bits, everything else a double).
    #[test]
    fn hues_match_the_web_client() {
        assert_eq!(tile_hue("alice"), TILE_HUE_ALICE);
        assert_eq!(tile_hue("ben.smith"), TILE_HUE_BEN);
    }

    const TILE_HUE_ALICE: f32 = 0.0;
    const TILE_HUE_BEN: f32 = 72.0;

    /// The web's `useVoicePublishPermissions` strings: one generic reason each, and the timeout's
    /// reason for all three while one runs.
    #[test]
    fn blocked_controls_give_the_webs_reasons() {
        let table = [
            (None, "You can't speak in this channel"),
            (Some("3:40 PM"), "Timed out: you can listen until 3:40 PM"),
        ];
        for (timeout, speak) in table {
            assert_eq!(speak_blocked_reason(timeout), speak);
            assert_eq!(
                camera_label_for(ShareLook::NotAllowed, timeout),
                if timeout.is_some() {
                    speak
                } else {
                    "You can't use video in this channel"
                }
            );
            assert_eq!(
                screen_label_for(ShareLook::NotAllowed, timeout),
                if timeout.is_some() {
                    speak
                } else {
                    "You can't share your screen in this channel"
                }
            );
        }
        // Only a button that can't be used says why; the others keep their names, whatever the
        // timeout says (a share already running can still be stopped).
        assert_eq!(
            camera_label_for(ShareLook::On, Some("3:40 PM")),
            "Turn off camera"
        );
        assert_eq!(
            screen_label_for(ShareLook::Off, Some("3:40 PM")),
            "Share screen"
        );
    }

    /// The mic's reason: a moderator's mute first, then the channel's (or the timeout's), and
    /// nothing while the engine hasn't reported permissions yet.
    #[test]
    fn the_mic_reason_follows_who_blocked_it() {
        let call = |status, may_speak, server_muted| VoiceView {
            status,
            server_muted,
            local: LocalMediaView {
                may_speak,
                ..LocalMediaView::default()
            },
            ..VoiceView::default()
        };
        let connected = VoiceStatus::Connected;
        assert_eq!(
            mic_blocked_reason(&call(connected, true, false), None),
            None
        );
        assert_eq!(
            mic_blocked_reason(&call(connected, false, false), None).as_deref(),
            Some("You can't speak in this channel")
        );
        assert_eq!(
            mic_blocked_reason(&call(connected, false, false), Some("3:40 PM")).as_deref(),
            Some("Timed out: you can listen until 3:40 PM")
        );
        assert_eq!(
            mic_blocked_reason(&call(connected, false, true), Some("3:40 PM")).as_deref(),
            Some("A moderator muted you")
        );
        for status in [VoiceStatus::Connecting, VoiceStatus::Reconnecting] {
            assert_eq!(mic_blocked_reason(&call(status, false, false), None), None);
        }
    }

    /// The bar's second line says nobody hears you, rather than "Voice Connected".
    #[test]
    fn the_bar_says_when_nobody_can_hear_you() {
        let mut model = VoiceStageModel {
            voice: VoiceView {
                status: VoiceStatus::Connected,
                local: LocalMediaView::default(),
                ..VoiceView::default()
            },
            ..VoiceStageModel::default()
        };
        assert_eq!(bar_subtitle(&model), "You can't speak in this channel");
        model.timed_out_until = Some("3:40 PM".into());
        assert_eq!(
            bar_subtitle(&model),
            "Timed out: you can listen until 3:40 PM"
        );
        model.voice.local.may_speak = true;
        assert_eq!(bar_subtitle(&model), "Voice Connected");
    }

    #[test]
    fn buttons_follow_the_share_and_the_permission() {
        let failed = LocalShare::Failed {
            message: "no".into(),
        };
        assert_eq!(ShareLook::of(&LocalShare::Off, true), ShareLook::Off);
        assert_eq!(
            ShareLook::of(&LocalShare::Starting, true),
            ShareLook::Starting
        );
        assert_eq!(ShareLook::of(&LocalShare::On, true), ShareLook::On);
        assert_eq!(ShareLook::of(&failed, true), ShareLook::Failed);
        assert_eq!(
            ShareLook::of(&LocalShare::Off, false),
            ShareLook::NotAllowed
        );
        assert_eq!(ShareLook::of(&failed, false), ShareLook::NotAllowed);
        assert_eq!(ShareLook::of(&LocalShare::On, false), ShareLook::On);
        assert!(!ShareLook::Starting.clickable());
        assert!(!ShareLook::NotAllowed.clickable());
        assert!(ShareLook::Failed.clickable());
        assert_eq!(camera_label(ShareLook::On), "Turn off camera");
        assert_eq!(screen_label(ShareLook::Off), "Share screen");
    }

    #[test]
    fn the_subtitle_says_what_failed_then_what_is_sent() {
        let mut model = VoiceStageModel::default();
        assert_eq!(bar_subtitle(&model), "Voice Connected");
        model.voice.local.screen = LocalShare::Starting;
        assert_eq!(bar_subtitle(&model), "Choosing what to share\u{2026}");
        model.voice.local.screen = LocalShare::On;
        assert_eq!(bar_subtitle(&model), "Sharing your screen");
        model.voice.local.screen_audio = LocalShare::Failed {
            message: "no PipeWire".into(),
        };
        assert_eq!(
            bar_subtitle(&model),
            "Sharing your screen (audio failed: no PipeWire)"
        );
        model.voice.local.camera = LocalShare::Failed {
            message: "no camera".into(),
        };
        assert_eq!(bar_subtitle(&model), "Camera failed: no camera");
    }

    /// While video isn't allowed, why nobody hears you beats why the camera went.
    #[test]
    fn a_mute_or_timeout_wins_over_a_camera_failure_while_video_is_not_allowed() {
        let mut model = VoiceStageModel {
            voice: VoiceView {
                status: VoiceStatus::Connected,
                local: LocalMediaView {
                    camera: LocalShare::Failed {
                        message: "you can't use video in this channel".into(),
                    },
                    may_speak: true,
                    ..LocalMediaView::default()
                },
                ..VoiceView::default()
            },
            ..VoiceStageModel::default()
        };
        let camera = "Camera failed: you can't use video in this channel";
        // Only the video right is gone: the camera line is the news.
        assert_eq!(bar_subtitle(&model), camera);
        model.voice.local.may_speak = false;
        model.timed_out_until = Some("3:40 PM".into());
        assert_eq!(
            bar_subtitle(&model),
            "Timed out: you can listen until 3:40 PM"
        );
        model.voice.server_muted = true;
        assert_eq!(bar_subtitle(&model), "Muted by a moderator");
        model.voice.local.may_camera = true;
        assert_eq!(bar_subtitle(&model), camera);
        // The screen share's failure follows the same rule.
        model.voice.local.camera = LocalShare::Off;
        model.voice.local.screen = LocalShare::Failed {
            message: "you can't share your screen in this channel".into(),
        };
        assert_eq!(bar_subtitle(&model), "Muted by a moderator");
        model.voice.local.may_share = true;
        assert_eq!(
            bar_subtitle(&model),
            "Screen share failed: you can't share your screen in this channel"
        );
    }

    #[test]
    fn only_trouble_shows_on_a_tile() {
        assert!(QualityLevel::Poor.is_trouble());
        assert!(!QualityLevel::Good.is_trouble());
        assert_eq!(QualityLevel::Good.bars(), 2);
    }
}
