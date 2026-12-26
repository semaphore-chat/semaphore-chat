//! Our own screen and window picker, for platforms whose system has none to offer us (X11,
//! Windows), and the dialog that asks how a share is sent. On Wayland the xdg portal's dialog picks
//! the source, so there is no grid: the dialog only carries the settings and a fresh-pick link.
//!
//! The owner keeps a [`ShareDialogModel`] and redraws [`share_dialog`] from it; the dialog only says
//! what was clicked.

use crate::kit::{
    Button, ControlSize, Dialog, Orientation, RadioGroup, RadioOption, Switch, TabItem, Tabs,
    Variant, text,
};
use crate::theme::{Sem, SemTheme as _};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{ScreenShareRequest, ShareResolution, local_replay_share_line};
use semaphore_core::platform::{CaptureKind, CaptureSource, LAST_SYSTEM_PICK, Thumbnail};
use semaphore_design::lounge::{RADIUS_CARD, RADIUS_MD, SPACE_MD, SPACE_XS};
use std::rc::Rc;
use std::sync::Arc;

/// The size thumbnails are asked for, on their long side.
pub const THUMBNAIL_PX: u32 = 320;

/// The frame rates the dialog offers. Anything else in settings reads as 30.
pub const SHARE_FPS: [u32; 3] = [15, 30, 60];

const TILE_W: f32 = 184.;
const TILE_IMAGE_H: f32 = 104.;

/// A source as the picker draws it: its thumbnail decoded once, not on every frame.
#[derive(Clone)]
pub struct PickerSource {
    pub id: String,
    pub name: String,
    pub kind: CaptureKind,
    pub image: Option<Arc<RenderImage>>,
    /// The source's own size, when its thumbnail frame told us.
    pub size: Option<(u32, u32)>,
}

impl PickerSource {
    pub fn from_capture(source: &CaptureSource) -> Self {
        Self {
            id: source.id.clone(),
            name: source.name.clone(),
            kind: source.kind,
            image: source.thumbnail.as_ref().and_then(thumbnail_image),
            size: source.size,
        }
    }
}

/// GPUI's `RenderImage` frames are BGRA already, as thumbnails are.
pub fn thumbnail_image(thumbnail: &Thumbnail) -> Option<Arc<RenderImage>> {
    let buffer =
        image::RgbaImage::from_raw(thumbnail.width, thumbnail.height, thumbnail.bgra.clone())?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

#[derive(Clone)]
pub enum PickerState {
    /// Listing sources and taking thumbnails, which can take a moment.
    Loading,
    Ready(Vec<PickerSource>),
    Failed(String),
}

#[derive(Clone)]
pub struct PickerModel {
    pub state: PickerState,
    pub tab: CaptureKind,
    pub selected: Option<String>,
}

impl PickerModel {
    pub fn loading() -> Self {
        Self {
            state: PickerState::Loading,
            tab: CaptureKind::Screen,
            selected: None,
        }
    }

    /// The sources arrived. Opens on screens, or on windows when there are no screens.
    pub fn ready(sources: Vec<PickerSource>) -> Self {
        let tab = if sources.is_empty() || sources.iter().any(|s| s.kind == CaptureKind::Screen) {
            CaptureKind::Screen
        } else {
            CaptureKind::Window
        };
        Self {
            state: PickerState::Ready(sources),
            tab,
            selected: None,
        }
    }

    pub fn failed(why: String) -> Self {
        Self {
            state: PickerState::Failed(why),
            tab: CaptureKind::Screen,
            selected: None,
        }
    }

    pub fn count(&self, kind: CaptureKind) -> usize {
        match &self.state {
            PickerState::Ready(sources) => sources.iter().filter(|s| s.kind == kind).count(),
            _ => 0,
        }
    }

    /// The sources on the open tab.
    pub fn shown(&self) -> Vec<&PickerSource> {
        match &self.state {
            PickerState::Ready(sources) => sources.iter().filter(|s| s.kind == self.tab).collect(),
            _ => Vec::new(),
        }
    }

    /// Switches tab. A selection on the other tab is dropped, so Share never shares something
    /// that isn't on screen.
    pub fn set_tab(&mut self, tab: CaptureKind) {
        if self.tab != tab {
            self.tab = tab;
            self.selected = None;
        }
    }

    /// Selects a source on the open tab; anything else is ignored.
    pub fn select(&mut self, id: &str) {
        if self.shown().iter().any(|s| s.id == id) {
            self.selected = Some(id.to_owned());
        }
    }
}

/// The web's resolution presets (`ScreenSourcePicker`), smallest first, then the source's own size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareResolutionChoice {
    P480,
    P720,
    P1080,
    P1440,
    P2160,
    Source,
}

impl ShareResolutionChoice {
    pub const ALL: [Self; 6] = [
        Self::P480,
        Self::P720,
        Self::P1080,
        Self::P1440,
        Self::P2160,
        Self::Source,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::P480 => "480p",
            Self::P720 => "720p",
            Self::P1080 => "1080p",
            Self::P1440 => "1440p",
            Self::P2160 => "4K",
            Self::Source => "Source",
        }
    }

    pub fn from_core(resolution: ShareResolution) -> Self {
        match resolution {
            ShareResolution::P480 => Self::P480,
            ShareResolution::P720 => Self::P720,
            ShareResolution::P1080 => Self::P1080,
            ShareResolution::P1440 => Self::P1440,
            ShareResolution::P2160 => Self::P2160,
            ShareResolution::Native => Self::Source,
        }
    }

    pub fn to_core(self) -> ShareResolution {
        match self {
            Self::P480 => ShareResolution::P480,
            Self::P720 => ShareResolution::P720,
            Self::P1080 => ShareResolution::P1080,
            Self::P1440 => ShareResolution::P1440,
            Self::P2160 => ShareResolution::P2160,
            Self::Source => ShareResolution::Native,
        }
    }

    /// The box the share is scaled down to fit, as the encoder's `publish::bounds` (the web's
    /// widths and heights); `None` for the source's own size.
    pub fn bounds(self) -> Option<(u32, u32)> {
        match self {
            Self::P480 => Some((854, 480)),
            Self::P720 => Some((1280, 720)),
            Self::P1080 => Some((1920, 1080)),
            Self::P1440 => Some((2560, 1440)),
            Self::P2160 => Some((3840, 2160)),
            Self::Source => None,
        }
    }

    fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|choice| *choice == self)
            .unwrap_or(2)
    }

    fn from_index(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or(Self::P1080)
    }
}

/// What a share would send, as the owner works it out from the encoder's own table: the size
/// sent and every simulcast layer's bitrate ceiling added up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UploadEstimate {
    pub bits_per_second: u64,
    pub width: u32,
    pub height: u32,
    /// Worked out from the preset's box, with no source size to go by: a ceiling, said "Up to".
    pub at_most: bool,
}

/// What the replay of this share would take, while replays are recorded on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShareReplay {
    /// The replay length set.
    pub minutes: u32,
    /// What is recorded, in bits a second; `None` while the size isn't known.
    pub bits_per_second: Option<u64>,
    /// The largest file the server takes; `None` while not known.
    pub limit_bytes: Option<u64>,
}

/// Where the source comes from: our grid, or the Wayland portal's own dialog after Share.
#[derive(Clone)]
pub enum ShareMode {
    Listed(PickerModel),
    Portal,
}

/// The share dialog's state: how to send the share, and (on X11/Windows) what to send.
#[derive(Clone)]
pub struct ShareDialogModel {
    pub resolution: ShareResolutionChoice,
    pub fps: u32,
    /// The saved switch. The request only sends audio where the platform can capture it.
    pub audio: bool,
    /// Whether this build has a system-audio capturer (`LiveKitEngine::can_share_system_audio`).
    pub audio_supported: bool,
    pub mode: ShareMode,
    /// Wayland, after a share the portal can restore: whether to share that again (`Some(true)`,
    /// as it opens) or have the portal ask. `None`: nothing to offer.
    pub portal_again: Option<bool>,
    /// The upload line's figures, which the owner fills in (`None`: it can't know yet, as for
    /// Source before the portal has picked).
    pub upload: Option<UploadEstimate>,
    /// The replay line's figures, the owner's too; `None`: no line.
    pub replay: Option<ShareReplay>,
}

impl ShareDialogModel {
    pub fn new(
        resolution: ShareResolution,
        fps: u32,
        audio: bool,
        audio_supported: bool,
        mode: ShareMode,
    ) -> Self {
        Self {
            resolution: ShareResolutionChoice::from_core(resolution),
            fps: normalize_fps(fps),
            audio,
            audio_supported,
            mode,
            portal_again: None,
            upload: None,
            replay: None,
        }
    }

    /// The portal's last choice can be shared again. Does nothing to our own grid.
    pub fn offer_again(&mut self) {
        if self.is_portal() {
            self.portal_again = Some(true);
        }
    }

    /// Ignored with nothing offered.
    pub fn set_portal_again(&mut self, again: bool) {
        if let Some(offered) = &mut self.portal_again {
            *offered = again;
        }
    }

    pub fn set_resolution(&mut self, resolution: ShareResolutionChoice) {
        self.resolution = resolution;
    }

    /// Only 15, 30 and 60 are offered; anything else is ignored.
    pub fn set_fps(&mut self, fps: u32) {
        if SHARE_FPS.contains(&fps) {
            self.fps = fps;
        }
    }

    pub fn set_audio(&mut self, audio: bool) {
        self.audio = audio;
    }

    /// The audio switch exists only where the engine can capture the system's audio.
    pub fn shows_audio(&self) -> bool {
        self.audio_supported
    }

    /// On Wayland the portal chooses, so Share is always possible; in the grid a source must be
    /// selected first.
    pub fn can_share(&self) -> bool {
        match &self.mode {
            ShareMode::Portal => true,
            ShareMode::Listed(picker) => picker.selected.is_some(),
        }
    }

    pub fn source_id(&self) -> Option<String> {
        match &self.mode {
            ShareMode::Listed(picker) => picker.selected.clone(),
            ShareMode::Portal => {
                (self.portal_again == Some(true)).then(|| LAST_SYSTEM_PICK.to_owned())
            }
        }
    }

    /// The selected source's size, when its thumbnail frame told us. Never on Wayland.
    pub fn source_size(&self) -> Option<(u32, u32)> {
        let ShareMode::Listed(picker) = &self.mode else {
            return None;
        };
        let id = picker.selected.as_deref()?;
        picker.shown().into_iter().find(|s| s.id == id)?.size
    }

    /// A preset whose box holds the selected source both ways (`fit_capture` then sends the
    /// source as it is, as Source does), so it isn't offered. A box the source's exact size stays:
    /// 1080p on a 1080p screen. Nothing is, with no source size to go by.
    pub fn too_big(&self, choice: ShareResolutionChoice) -> bool {
        match (self.source_size(), choice.bounds()) {
            (Some(size), Some(bounds)) => {
                bounds.0 >= size.0 && bounds.1 >= size.1 && bounds != size
            }
            _ => false,
        }
    }

    /// The choice the dialog shows and sends: the saved one, or Source while that one is too big
    /// for the picked source. The saved choice is kept, for a bigger source next time.
    pub fn shown_resolution(&self) -> ShareResolutionChoice {
        if self.too_big(self.resolution) {
            ShareResolutionChoice::Source
        } else {
            self.resolution
        }
    }

    /// "About 7.7 Mbps upload at 1920×1080, 30 fps", or "Up to …" from a preset's box alone.
    pub fn upload_line(&self) -> String {
        match self.upload {
            Some(estimate) => format!(
                "{} {:.1} Mbps upload at {}\u{d7}{}, {} fps",
                if estimate.at_most { "Up to" } else { "About" },
                estimate.bits_per_second as f64 / 1_000_000.,
                estimate.width,
                estimate.height,
                self.fps,
            ),
            None => format!(
                "The upload depends on the size of what you share, at {} fps.",
                self.fps
            ),
        }
    }

    /// "Replay: up to about 1.4 GB on this computer. …", with replays recorded here.
    pub fn replay_line(&self) -> Option<String> {
        self.replay.map(|replay| {
            local_replay_share_line(replay.minutes, replay.bits_per_second, replay.limit_bytes)
        })
    }

    pub fn is_portal(&self) -> bool {
        matches!(self.mode, ShareMode::Portal)
    }

    /// What to ask core for. A source id comes from the grid; on Wayland the portal's picker
    /// chooses after the request.
    pub fn request(&self) -> ScreenShareRequest {
        ScreenShareRequest {
            source_id: self.source_id(),
            resolution: self.shown_resolution().to_core(),
            fps: self.fps,
            audio: self.audio && self.audio_supported,
        }
    }
}

fn normalize_fps(fps: u32) -> u32 {
    if SHARE_FPS.contains(&fps) { fps } else { 30 }
}

type Handler<T> = Rc<dyn Fn(T, &mut Window, &mut App)>;
type Action = Rc<dyn Fn(&mut Window, &mut App)>;

/// What the dialog's clicks do. The owner updates its `ShareDialogModel` and redraws.
#[derive(Clone)]
pub struct ShareDialogActions {
    pub on_resolution: Handler<ShareResolutionChoice>,
    pub on_fps: Handler<u32>,
    pub on_audio: Handler<bool>,
    pub on_tab: Handler<CaptureKind>,
    pub on_select: Handler<String>,
    /// `true`: share the portal's last choice again.
    pub on_portal_again: Handler<bool>,
    pub on_share: Action,
    pub on_cancel: Action,
}

fn tile(
    source: &PickerSource,
    selected: bool,
    on_select: Handler<String>,
    sem: &Sem,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let id = source.id.clone();
    let element_id: SharedString = format!("share-source-{}", source.id).into();
    let focus =
        crate::kit::focus_handle(&ElementId::Name(element_id.clone()), window, cx).tab_stop(true);
    let (accent, fill, text_color, hairline) = (
        sem.role.accent,
        sem.role.fill,
        sem.role.text,
        sem.role.hairline,
    );
    let selected_tint = Hsla { a: 0.12, ..accent };
    let ring = if selected {
        accent
    } else if focus.is_focused(window) {
        sem.role.focus
    } else {
        gpui_kit::transparent_black()
    };
    let picture = div()
        .w(px(TILE_W - 8.))
        .h(px(TILE_IMAGE_H))
        .rounded(px(RADIUS_MD))
        .overflow_hidden()
        .bg(fill)
        .flex()
        .items_center()
        .justify_center()
        .child(match &source.image {
            Some(image) => img(ImageSource::Render(image.clone()))
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            None => text(Variant::Body2, "No preview")
                .text_color(text_color)
                .into_any_element(),
        });
    let click = on_select.clone();
    let key = on_select;
    let click_id = id.clone();
    let key_id = id;
    div()
        .id(ElementId::Name(element_id))
        .w(px(TILE_W))
        .p(px(4.))
        .rounded(px(RADIUS_CARD))
        .border_2()
        .border_color(ring)
        .when(selected, |tile| tile.bg(selected_tint))
        .cursor_pointer()
        .hover(move |style| style.bg(fill))
        .flex()
        .flex_col()
        .gap(px(SPACE_XS))
        .track_focus(&focus)
        .tab_stop(true)
        .role(Role::Button)
        .aria_label(source.name.clone())
        .test_support()
        .on_click(move |_, window, cx| click(click_id.clone(), window, cx))
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                key(key_id.clone(), window, cx);
            }
        })
        .child(picture)
        .child(
            div()
                .px(px(4.))
                .pb(px(2.))
                .text_sm()
                .text_color(text_color)
                .truncate()
                .child(source.name.clone()),
        )
        .when(!selected && !focus.is_focused(window), |tile| {
            tile.border_color(hairline)
        })
}

/// The tabs and grid inside the share dialog.
fn source_grid(
    model: &PickerModel,
    actions: &ShareDialogActions,
    sem: &Sem,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let selected = match model.tab {
        CaptureKind::Screen => 0,
        CaptureKind::Window => 1,
    };
    let items = vec![
        TabItem::new("Screens")
            .id("share-tab-screens")
            .count(model.count(CaptureKind::Screen) as u32),
        TabItem::new("Windows")
            .id("share-tab-windows")
            .count(model.count(CaptureKind::Window) as u32),
    ];
    let on_tab = actions.on_tab.clone();
    let tabs = Tabs::items("share-tabs", items, selected)
        .segmented()
        .on_select(move |index, window, cx| {
            on_tab(
                if index == 0 {
                    CaptureKind::Screen
                } else {
                    CaptureKind::Window
                },
                window,
                cx,
            )
        });

    let muted = sem.role.text_secondary;
    let body = match &model.state {
        PickerState::Loading => div()
            .h(px(200.))
            .flex()
            .items_center()
            .justify_center()
            .child(text(Variant::Body2, "Loading screens and windows\u{2026}").text_color(muted))
            .into_any_element(),
        PickerState::Failed(why) => div()
            .h(px(120.))
            .flex()
            .items_center()
            .justify_center()
            .child(
                text(
                    Variant::Body2,
                    format!("Couldn't list what to share: {why}"),
                )
                .text_color(sem.role.danger),
            )
            .into_any_element(),
        PickerState::Ready(_) => {
            let shown = model.shown();
            if shown.is_empty() {
                div()
                    .h(px(120.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        text(
                            Variant::Body2,
                            match model.tab {
                                CaptureKind::Screen => "No screens to share",
                                CaptureKind::Window => "No windows to share",
                            },
                        )
                        .text_color(muted),
                    )
                    .into_any_element()
            } else {
                div()
                    .id("share-sources")
                    .max_h(px(340.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_wrap()
                    .gap(px(SPACE_MD))
                    .children(shown.into_iter().map(|source| {
                        tile(
                            source,
                            model.selected.as_deref() == Some(source.id.as_str()),
                            actions.on_select.clone(),
                            sem,
                            window,
                            cx,
                        )
                    }))
                    .into_any_element()
            }
        }
    };

    div()
        .flex()
        .flex_col()
        .gap(px(SPACE_MD))
        .child(tabs)
        .child(body)
}

/// The share dialog, on every platform. Wayland carries the settings and the notice that its
/// portal picks next; X11 and Windows also carry the screens-and-windows grid.
pub fn share_dialog(
    model: &ShareDialogModel,
    actions: ShareDialogActions,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let sem = cx.sem().clone();
    let muted = sem.role.text_secondary;

    let resolution = {
        let on_resolution = actions.on_resolution.clone();
        RadioGroup::new(
            "share-resolution",
            "Resolution",
            ShareResolutionChoice::ALL
                .into_iter()
                .map(|choice| {
                    let too_big = model.too_big(choice);
                    RadioOption::new(choice.label())
                        .disabled(too_big)
                        .tip(too_big.then_some("Bigger than the source you picked"))
                })
                .collect(),
            Some(model.shown_resolution().index()),
        )
        .orientation(Orientation::Horizontal)
        .on_change(move |index, window, cx| {
            on_resolution(ShareResolutionChoice::from_index(index), window, cx)
        })
    };
    let fps = {
        let on_fps = actions.on_fps.clone();
        RadioGroup::new(
            "share-fps",
            "Frame rate",
            SHARE_FPS
                .into_iter()
                .map(|fps| RadioOption::new(format!("{fps} fps")))
                .collect(),
            SHARE_FPS.iter().position(|fps| *fps == model.fps),
        )
        .orientation(Orientation::Horizontal)
        .on_change(move |index, window, cx| {
            if let Some(fps) = SHARE_FPS.get(index) {
                on_fps(*fps, window, cx);
            }
        })
    };
    // The six presets get a row of their own; frame rate and audio share the next.
    let mut rate_row = div()
        .flex()
        .flex_wrap()
        .items_start()
        .gap(px(SPACE_MD))
        .child(div().flex_1().min_w(px(240.)).child(fps));
    if model.shows_audio() {
        let on_audio = actions.on_audio.clone();
        rate_row = rate_row.child(
            div().flex_1().min_w(px(240.)).child(
                Switch::new("share-audio", "Share audio", model.audio)
                    .description("Send the system's audio with your screen")
                    .on_change(move |checked, window, cx| on_audio(checked, window, cx)),
            ),
        );
    }
    let settings = div()
        .flex()
        .flex_col()
        .gap(px(SPACE_MD))
        .child(resolution)
        .child(rate_row)
        .child(
            div()
                .id("share-upload")
                .test_support()
                .aria_label(model.upload_line())
                .child(text(Variant::Caption, model.upload_line()).text_color(muted)),
        )
        .children(model.replay_line().map(|line| {
            div()
                .id("share-replay")
                .test_support()
                .aria_label(line.clone())
                .child(text(Variant::Caption, line).text_color(muted))
        }));

    let content = match &model.mode {
        ShareMode::Portal => {
            let what = model.portal_again.map(|again| {
                let on_again = actions.on_portal_again.clone();
                RadioGroup::new(
                    "share-what",
                    "What to share",
                    vec![
                        RadioOption::new("Same as last time"),
                        RadioOption::new("Something else"),
                    ],
                    Some(usize::from(!again)),
                )
                .orientation(Orientation::Horizontal)
                .on_change(move |index, window, cx| on_again(index == 0, window, cx))
            });
            // A repeat can still end in the system's dialog: a closed window, say.
            let next = if model.portal_again == Some(true) {
                "If it's no longer available, you'll be asked to choose."
            } else {
                "You'll choose a window or screen next."
            };
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_MD))
                .children(what)
                .child(text(Variant::Body2, next).text_color(muted))
                .into_any_element()
        }
        ShareMode::Listed(picker) => div()
            .flex()
            .flex_col()
            .gap(px(SPACE_MD))
            .child(source_grid(picker, &actions, &sem, window, cx))
            .into_any_element(),
    };

    let cancel = actions.on_cancel.clone();
    let share = actions.on_share.clone();
    Dialog::new("share-your-screen-dialog", "Share your screen")
        .width(680.)
        .body(
            div()
                .flex()
                .flex_col()
                .gap(px(20.))
                .child(settings)
                .child(content),
        )
        .action(
            Button::new("share-cancel", "Cancel")
                .ghost()
                .on_click(move |_, window, cx| cancel(window, cx)),
        )
        .action(
            Button::new("share-confirm", "Share")
                .primary()
                .size(ControlSize::Md)
                .disabled(!model.can_share())
                .on_click(move |_, window, cx| share(window, cx)),
        )
        .on_close(move |window, cx| (actions.on_cancel)(window, cx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::rust_2024::test;

    fn source(id: &str, kind: CaptureKind) -> PickerSource {
        PickerSource {
            id: id.into(),
            name: id.into(),
            kind,
            image: None,
            size: None,
        }
    }

    fn portal(
        resolution: ShareResolution,
        fps: u32,
        audio: bool,
        supported: bool,
    ) -> ShareDialogModel {
        ShareDialogModel::new(resolution, fps, audio, supported, ShareMode::Portal)
    }

    fn grid(supported: bool) -> ShareDialogModel {
        ShareDialogModel::new(
            ShareResolution::P1080,
            30,
            true,
            supported,
            ShareMode::Listed(PickerModel::ready(vec![
                source("s1", CaptureKind::Screen),
                source("w1", CaptureKind::Window),
            ])),
        )
    }

    #[test]
    fn opens_on_screens_or_on_windows_when_there_are_none() {
        let both = PickerModel::ready(vec![
            source("w1", CaptureKind::Window),
            source("s1", CaptureKind::Screen),
        ]);
        assert_eq!(both.tab, CaptureKind::Screen);
        assert_eq!(both.shown().len(), 1);
        assert_eq!(both.count(CaptureKind::Window), 1);
        let windows = PickerModel::ready(vec![source("w1", CaptureKind::Window)]);
        assert_eq!(windows.tab, CaptureKind::Window);
    }

    #[test]
    fn a_selection_is_only_ever_on_the_open_tab() {
        let mut picker = PickerModel::ready(vec![
            source("s1", CaptureKind::Screen),
            source("w1", CaptureKind::Window),
        ]);
        picker.select("w1");
        assert_eq!(picker.selected, None, "not on this tab");
        picker.select("s1");
        assert_eq!(picker.selected.as_deref(), Some("s1"));
        picker.set_tab(CaptureKind::Window);
        assert_eq!(picker.selected, None, "switching tab drops it");
        picker.select("w1");
        assert_eq!(picker.selected.as_deref(), Some("w1"));
    }

    #[test]
    fn thumbnails_keep_their_bytes() {
        let thumbnail = Thumbnail {
            width: 2,
            height: 1,
            bgra: vec![1, 2, 3, 255, 4, 5, 6, 255],
        };
        let image = thumbnail_image(&thumbnail).expect("sized right");
        assert_eq!(image.as_bytes(0), Some(&thumbnail.bgra[..]));
        let wrong = Thumbnail {
            width: 3,
            ..thumbnail
        };
        assert!(thumbnail_image(&wrong).is_none());
    }

    #[test]
    fn the_saved_defaults_open_the_dialog() {
        let model = portal(ShareResolution::P1080, 30, true, true);
        assert_eq!(model.resolution, ShareResolutionChoice::P1080);
        assert_eq!(model.fps, 30);
        assert!(model.audio);
        assert!(model.can_share());
        let request = model.request();
        assert_eq!(request.resolution, ShareResolution::P1080);
        assert_eq!(request.fps, 30);
        assert!(request.audio);
        assert_eq!(request.source_id, None, "the portal chooses");
        // Values the settings file might hold, brought into what the dialog offers.
        assert_eq!(normalize_fps(7), 30);
        assert_eq!(normalize_fps(60), 60);
    }

    #[test]
    fn the_last_system_choice_is_offered_first_and_can_be_swapped_for_another() {
        let mut model = portal(ShareResolution::P1080, 30, false, false);
        assert_eq!(model.portal_again, None, "nothing to offer");
        model.set_portal_again(true);
        assert_eq!(model.portal_again, None, "still nothing");
        model.offer_again();
        assert_eq!(model.portal_again, Some(true));
        assert_eq!(model.request().source_id.as_deref(), Some(LAST_SYSTEM_PICK));
        model.set_portal_again(false);
        assert_eq!(model.request().source_id, None, "the portal asks");
        assert!(model.can_share());
        let mut listed = grid(false);
        listed.offer_again();
        assert_eq!(listed.portal_again, None, "our grid has its own selection");
    }

    #[test]
    fn every_preset_the_web_has_is_offered_and_kept_as_it_is() {
        let labels: Vec<_> = ShareResolutionChoice::ALL.map(|c| c.label()).into();
        assert_eq!(labels, ["480p", "720p", "1080p", "1440p", "4K", "Source"]);
        for choice in ShareResolutionChoice::ALL {
            assert_eq!(ShareResolutionChoice::from_core(choice.to_core()), choice);
            assert_eq!(ShareResolutionChoice::from_index(choice.index()), choice);
            let model = portal(choice.to_core(), 30, false, false);
            assert_eq!(model.request().resolution, choice.to_core());
        }
        assert_eq!(ShareResolutionChoice::P480.bounds(), Some((854, 480)));
        assert_eq!(ShareResolutionChoice::P2160.bounds(), Some((3840, 2160)));
        assert_eq!(ShareResolutionChoice::Source.bounds(), None);
    }

    #[test]
    fn presets_bigger_than_the_picked_source_are_not_offered() {
        let sized = |id: &str, size| PickerSource {
            size: Some(size),
            ..source(id, CaptureKind::Screen)
        };
        let mut model = ShareDialogModel::new(
            ShareResolution::P1080,
            30,
            false,
            false,
            ShareMode::Listed(PickerModel::ready(vec![
                sized("qhd", (2560, 1440)),
                sized("tall", (1080, 1920)),
                sized("wide", (2560, 1080)),
                sized("fhd", (1920, 1080)),
                source("unknown", CaptureKind::Screen),
            ])),
        );
        let offered = |model: &ShareDialogModel| {
            ShareResolutionChoice::ALL
                .into_iter()
                .filter(|c| !model.too_big(*c))
                .map(|c| c.label())
                .collect::<Vec<_>>()
        };
        assert_eq!(offered(&model).len(), 6, "nothing picked: all of them");
        let pick = |model: &mut ShareDialogModel, id: &str| {
            if let ShareMode::Listed(picker) = &mut model.mode {
                picker.select(id);
            }
        };
        pick(&mut model, "qhd");
        assert_eq!(model.source_size(), Some((2560, 1440)));
        assert_eq!(
            offered(&model),
            ["480p", "720p", "1080p", "1440p", "Source"]
        );
        // Portrait: 1440p's box is wider but not taller, so it still scales it down.
        pick(&mut model, "tall");
        assert_eq!(
            offered(&model),
            ["480p", "720p", "1080p", "1440p", "Source"]
        );
        // Ultrawide: 1440p's box ties on width and holds it, so it would send it as it is.
        pick(&mut model, "wide");
        assert_eq!(offered(&model), ["480p", "720p", "1080p", "Source"]);
        // Exactly a box: that preset stays.
        pick(&mut model, "fhd");
        assert_eq!(offered(&model), ["480p", "720p", "1080p", "Source"]);
        pick(&mut model, "unknown");
        assert_eq!(offered(&model).len(), 6, "no size to go by");
        assert!(
            !portal(ShareResolution::P1080, 30, true, true).too_big(ShareResolutionChoice::P2160)
        );
    }

    #[test]
    fn the_upload_line_reads_the_owners_figures() {
        let mut model = portal(ShareResolution::P1080, 60, false, false);
        assert_eq!(
            model.upload_line(),
            "The upload depends on the size of what you share, at 60 fps."
        );
        let mut estimate = UploadEstimate {
            bits_per_second: 11_100_000,
            width: 1920,
            height: 1080,
            at_most: false,
        };
        model.upload = Some(estimate);
        assert_eq!(
            model.upload_line(),
            "About 11.1 Mbps upload at 1920\u{d7}1080, 60 fps"
        );
        estimate.at_most = true;
        model.upload = Some(estimate);
        assert_eq!(
            model.upload_line(),
            "Up to 11.1 Mbps upload at 1920\u{d7}1080, 60 fps"
        );
    }

    #[test]
    fn a_saved_preset_too_big_for_the_source_shows_and_sends_as_source() {
        let mut picker = PickerModel::ready(vec![PickerSource {
            size: Some((2560, 1440)),
            ..source("qhd", CaptureKind::Screen)
        }]);
        picker.select("qhd");
        let model = ShareDialogModel::new(
            ShareResolution::P2160,
            30,
            false,
            false,
            ShareMode::Listed(picker),
        );
        assert_eq!(model.resolution, ShareResolutionChoice::P2160, "kept");
        assert_eq!(model.shown_resolution(), ShareResolutionChoice::Source);
        assert_eq!(model.request().resolution, ShareResolution::Native);
    }

    #[test]
    fn changes_are_what_the_request_carries() {
        let mut model = grid(true);
        assert!(!model.can_share(), "nothing selected yet");
        model.set_resolution(ShareResolutionChoice::P720);
        model.set_fps(60);
        model.set_audio(false);
        assert_eq!(model.request().resolution, ShareResolution::P720);
        assert_eq!(model.request().fps, 60);
        assert!(!model.request().audio);
        model.set_fps(17);
        assert_eq!(model.fps, 60, "an unoffered rate is ignored");
        if let ShareMode::Listed(picker) = &mut model.mode {
            picker.select("s1");
        }
        assert!(model.can_share());
        assert_eq!(model.request().source_id.as_deref(), Some("s1"));
        assert_eq!(model.request().resolution, ShareResolution::P720);
    }

    #[test]
    fn the_audio_switch_shows_only_where_the_engine_can_capture_it() {
        let supported = portal(ShareResolution::P1080, 30, true, true);
        assert!(supported.shows_audio());
        assert!(supported.request().audio);
        let unsupported = portal(ShareResolution::P1080, 30, true, false);
        assert!(!unsupported.shows_audio());
        assert!(
            !unsupported.request().audio,
            "never ask for audio the platform can't capture"
        );
    }

    #[test]
    fn wayland_has_no_grid_and_always_can_share() {
        let model = portal(ShareResolution::P1080, 30, true, true);
        assert!(model.is_portal());
        assert!(model.can_share());
        assert_eq!(model.source_id(), None);
        let model = grid(true);
        assert!(!model.is_portal());
        assert!(!model.can_share());
        assert_eq!(model.source_id(), None);
    }
}
