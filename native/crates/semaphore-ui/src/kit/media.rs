//! MediaTile: a 16:9 rounded box for one participant's video, a shared screen, or their avatar,
//! as the web kit draws it (`frontend/src/kit/display/MediaTile.tsx`, `design/guide/components.md`).
//!
//! The tile has no video of its own. The call screen hands it a [`MediaTile::video`] slot: a
//! closure that gets a [`VideoSlot`] (how to fit the picture, the corner radius, what shows
//! outside the corners) and returns the element that paints the frames, a `canvas` over
//! `VideoFrames::paint` as the voice stage draws one today. The tile lays it out over its whole
//! box, under the caption.
//!
//! The web steps the avatar down with container queries. GPUI has none, so the centred contents
//! are laid out once per step and only the step that fits the tile's laid-out width is drawn
//! ([`ByWidth`]), in the same frame: nothing flickers on a resize.

use super::display::{Avatar, AvatarSize, Icon, outset, shown_name, styled, weighted};
use super::surface::{Surface, SurfaceScope, stand_out_fill, tint_base};
use crate::kit::{focus_handle, focus_ring, shows_focus, tipped_mark};
use crate::theme::SemTheme;
use gpui_kit::base::{self, TestSupportExt as _};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::{
    BORDER_FOCUS, BORDER_FOCUS_OFFSET, BORDER_SELECTED, ICON_SM, RADIUS_CARD, RADIUS_SM, SPACE_MD,
    SPACE_SM, SPACE_XS, TEXT_BODY_STRONG, TEXT_META,
};

/// What a tile shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    /// A shared screen, shown whole.
    Screen,
    /// A camera, filling the box.
    Camera,
    /// Someone with no video: their avatar. Never draws a video.
    Avatar,
}

/// A mark in the tile's top corner (`MediaTileStatus` on the web): what the person is, beyond
/// their picture. `Deafened` is the headphone-off mark; `Muted` is a self-mute, and `ServerMuted`
/// a moderator's: the same mic-off mark in red, since it is the one they can't undo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaStatus {
    Deafened,
    Muted,
    ServerMuted,
    /// Their app keeps the call's voices for a replay.
    Replay,
}

impl MediaStatus {
    /// The mark's name, as the tile says it after the person's.
    pub fn label(self) -> &'static str {
        match self {
            MediaStatus::Deafened => "Deafened",
            MediaStatus::Muted => "Muted",
            MediaStatus::ServerMuted => "Muted by a moderator",
            MediaStatus::Replay => "Replay includes voices",
        }
    }

    /// The mark's name in the tile's accessible name, lower-case as the web's.
    pub fn spoken(self) -> &'static str {
        match self {
            MediaStatus::Deafened => "deafened",
            MediaStatus::Muted => "muted",
            MediaStatus::ServerMuted => "muted by a moderator",
            MediaStatus::Replay => "replay includes voices",
        }
    }

    pub fn icon(self) -> LoungeIcon {
        match self {
            MediaStatus::Deafened => LoungeIcon::HeadphoneOff,
            MediaStatus::Muted | MediaStatus::ServerMuted => LoungeIcon::MicOff,
            MediaStatus::Replay => LoungeIcon::History,
        }
    }

    /// Imposed by a moderator: drawn red rather than in the tile's text colour.
    pub fn danger(self) -> bool {
        self == MediaStatus::ServerMuted
    }
}

impl MediaKind {
    /// How this kind's picture fits the tile.
    pub fn fit(self) -> VideoFit {
        match self {
            MediaKind::Screen => VideoFit::Contain,
            MediaKind::Camera | MediaKind::Avatar => VideoFit::Cover,
        }
    }
}

/// How a picture fits a tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoFit {
    /// The whole frame, with bars if the shape differs (a shared screen: a cropped edge is lost
    /// content).
    Contain,
    /// Fills the tile, cropping (a face).
    Cover,
}

/// What the video slot's element needs to paint like the tile.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoSlot {
    /// How to fit the frame in the tile.
    pub fit: VideoFit,
    /// The tile's corner radius. The tile clips the element to its box and masks the corners
    /// itself, so a frame painted square or oversized (cropped to cover) still comes out rounded.
    pub radius: Pixels,
    /// What shows outside the tile's rounded corners: the layer's colour, which a `Cover` paints
    /// back over the frame's square corners (GPUI's surface path clips to a rectangle only).
    pub corners: Hsla,
}

type VideoBuilder = Box<dyn FnOnce(VideoSlot) -> AnyElement>;

/// The 16:9 shape.
const RATIO: f32 = 16. / 9.;

/// What the centred avatar, gap and label take: `padding` each side, `space.sm` between, one meta
/// line.
fn stack_height(avatar: AvatarSize, padding: f32) -> f32 {
    2. * padding + avatar.px() + SPACE_SM + TEXT_META.line_height
}

/// The tile width at which a 16:9 box is as high as that stack.
fn width_for(height: f32) -> f32 {
    (height * 16. / 9.).ceil()
}

/// The tile widths below which the avatar steps down to `lg`, then to `md` with the smaller
/// padding, then the label goes. The web's `FITS_XL`, `FITS_LG` and `FITS_MD`.
pub fn media_tile_breakpoints() -> [f32; 3] {
    [
        width_for(stack_height(AvatarSize::Xl, SPACE_MD)),
        width_for(stack_height(AvatarSize::Lg, SPACE_MD)),
        width_for(stack_height(AvatarSize::Md, SPACE_SM)),
    ]
}

/// How the centred contents of a tile `width` px wide are drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MediaStep {
    /// The avatar's size (an `avatar` tile).
    pub avatar: AvatarSize,
    /// The padding round the centred stack.
    pub padding: f32,
    /// Whether the label shows under the avatar (the group's name always carries it).
    pub label: bool,
}

/// The step for a tile `width` px wide.
pub fn media_step(width: f32) -> MediaStep {
    let [xl, lg, md] = media_tile_breakpoints();
    let step = |avatar, padding, label| MediaStep {
        avatar,
        padding,
        label,
    };
    if width >= xl {
        step(AvatarSize::Xl, SPACE_MD, true)
    } else if width >= lg {
        step(AvatarSize::Lg, SPACE_MD, true)
    } else if width >= md {
        step(AvatarSize::Md, SPACE_SM, true)
    } else {
        step(AvatarSize::Md, SPACE_SM, false)
    }
}

/// The accessible name of a tile: the label (or "Unknown user"), ", speaking", then each mark.
pub fn media_tile_label(label: &str, speaking: bool) -> String {
    let name = shown_name(label);
    if speaking {
        format!("{name}, speaking")
    } else {
        name.to_owned()
    }
}

/// The tile's name with its marks after it, as the web kit does: "pri, speaking, deafened".
pub fn media_tile_status_label(label: &str, speaking: bool, status: &[MediaStatus]) -> String {
    let mut name = media_tile_label(label, speaking);
    for mark in status {
        name.push_str(", ");
        name.push_str(mark.spoken());
    }
    name
}

/// A 16:9 rounded box for one participant's video, shared screen or avatar. One group named by
/// its label (and ", speaking"); the picture inside is only a picture. Without video it shows the
/// label, and for `Avatar` a kit Avatar above it, stepping down as the tile narrows. As wide as its
/// container, which sets the size; leave two `border.selected` round it for the speaking ring.
#[derive(IntoElement)]
pub struct MediaTile {
    id: ElementId,
    label: SharedString,
    kind: MediaKind,
    speaking: bool,
    sound: Option<(SharedString, SharedString)>,
    status: Vec<MediaStatus>,
    controls: Vec<AnyElement>,
    controls_wrap: bool,
    avatar_file: Option<SharedString>,
    on: Option<Surface>,
    fit: Option<VideoFit>,
    video: Option<VideoBuilder>,
    press: Option<crate::kit::Action>,
    focus: Option<FocusHandle>,
    watch: Option<(SharedString, SharedString)>,
}

impl MediaTile {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, kind: MediaKind) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind,
            speaking: false,
            sound: None,
            status: Vec::new(),
            controls: Vec::new(),
            controls_wrap: false,
            avatar_file: None,
            on: None,
            fit: None,
            video: None,
            press: None,
            focus: None,
            watch: None,
        }
    }

    /// The whole tile is a button named by its label (the web's `onPress`): a click, or Enter or
    /// Space while it has the focus, calls this. It stops the click there.
    pub fn on_press(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.press = Some(std::rc::Rc::new(handler));
        self
    }

    /// The pressable tile's focus, for an owner that moves focus between tiles; otherwise it keeps
    /// its own under its id.
    pub fn track_focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    /// A `Screen` or `Camera` tile whose stream isn't being received: `person`'s avatar, their name
    /// beside the camera or screen icon, and `hint` ("Click to watch") under it. The label stays the
    /// tile's name. In a small tile the hint goes, then the name. Ignored once there is video.
    pub fn watch(mut self, person: impl Into<SharedString>, hint: impl Into<SharedString>) -> Self {
        self.watch = Some((person.into(), hint.into()));
        self
    }

    /// Someone is talking: the speaking ring, and ", speaking" in the name.
    pub fn speaking(mut self, speaking: bool) -> Self {
        self.speaking = speaking;
        self
    }

    /// The soundboard sound the person is playing: its emoji (a speaker without one) and name on a
    /// chip in the top-left corner, and ", playing <name>" in the tile's name.
    pub fn sound(mut self, emoji: Option<&str>, name: &str) -> Self {
        let emoji = emoji
            .filter(|emoji| !emoji.trim().is_empty())
            .unwrap_or("\u{1f50a}");
        self.sound = Some((emoji.to_owned().into(), name.to_owned().into()));
        self
    }

    /// The marks in the top corner (deafened, muted), also said in the tile's name.
    pub fn status(mut self, status: impl IntoIterator<Item = MediaStatus>) -> Self {
        self.status = status.into_iter().collect();
        self
    }

    /// The screen's own marks and buttons at the top left, in one row before the sound's chip.
    /// With `wrap` (a small tile) the row wraps inside the tile.
    pub fn controls(mut self, controls: impl IntoIterator<Item = AnyElement>, wrap: bool) -> Self {
        self.controls = controls.into_iter().collect();
        self.controls_wrap = wrap;
        self
    }

    /// The person's picture, for an `Avatar` tile: their avatar file, drawn over the initials once
    /// the app has it (as every other avatar), the initials while it loads and if it never does.
    pub fn avatar_file(mut self, file_id: Option<&str>) -> Self {
        self.avatar_file = file_id.map(|id| SharedString::from(id.to_owned()));
        self
    }

    /// The layer it is drawn on (otherwise the current [`SurfaceScope`]'s).
    pub fn on_surface(mut self, on: Surface) -> Self {
        self.on = Some(on);
        self
    }

    /// How the video fits, instead of the kind's own ([`MediaKind::fit`]): `Contain` for a camera
    /// shown whole on a focused stage, say.
    pub fn fit(mut self, fit: VideoFit) -> Self {
        self.fit = Some(fit);
        self
    }

    /// The video: an element that paints the frames over the whole tile, built with the tile's
    /// [`VideoSlot`]. Set it only while the track is live; without it, or for `Avatar`, the tile
    /// shows the label (and the avatar). Until the first frame, paint nothing: the tile's fill and
    /// the caption show. Like the web's `videoRef`, the slot is the tile's only video hook.
    pub fn video(mut self, build: impl FnOnce(VideoSlot) -> AnyElement + 'static) -> Self {
        self.video = Some(Box::new(build));
        self
    }
}

fn label_text(label: SharedString) -> Div {
    styled(weighted(TEXT_META, TEXT_BODY_STRONG.weight), label)
        .min_w_0()
        .max_w_full()
        .overflow_hidden()
        .text_ellipsis()
}

/// How a watch tile steps down with its width: the avatar, the padding, the name, the hint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WatchStep {
    pub avatar: AvatarSize,
    pub padding: f32,
    pub name: bool,
    pub hint: bool,
}

/// The widths at which a watch tile still holds: an `xl` avatar with name and hint, an `lg` one,
/// an `md` one, an `md` one with the name alone, and a `sm` one with the name.
pub fn watch_tile_breakpoints() -> [f32; 5] {
    let line = TEXT_META.line_height;
    let both = |avatar: AvatarSize, padding: f32| {
        2. * padding + avatar.px() + SPACE_SM + line + SPACE_XS + line
    };
    let named = |avatar: AvatarSize, padding: f32| 2. * padding + avatar.px() + SPACE_SM + line;
    [
        both(AvatarSize::Xl, SPACE_MD),
        both(AvatarSize::Lg, SPACE_MD),
        both(AvatarSize::Md, SPACE_SM),
        named(AvatarSize::Md, SPACE_SM),
        named(AvatarSize::Sm, SPACE_XS),
    ]
    .map(|height| (height * RATIO).ceil())
}

/// A watch tile's parts at `width`.
pub fn watch_step(width: f32) -> WatchStep {
    let [xl, lg, md, named, small] = watch_tile_breakpoints();
    let step = |avatar, padding, name, hint| WatchStep {
        avatar,
        padding,
        name,
        hint,
    };
    if width >= xl {
        step(AvatarSize::Xl, SPACE_MD, true, true)
    } else if width >= lg {
        step(AvatarSize::Lg, SPACE_MD, true, true)
    } else if width >= md {
        step(AvatarSize::Md, SPACE_SM, true, true)
    } else if width >= named {
        step(AvatarSize::Md, SPACE_SM, true, false)
    } else {
        step(AvatarSize::Sm, SPACE_XS, width >= small, false)
    }
}

impl RenderOnce for MediaTile {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let sem = cx.sem().clone();
        let on = Surface::or_current(self.on, cx);
        let behind = tint_base(&sem, on);
        let mut name = media_tile_status_label(&self.label, self.speaking, &self.status);
        if let Some((_, sound)) = &self.sound {
            name.push_str(", playing ");
            name.push_str(sound);
        }
        // Opaque, and shrinks to what the row leaves it.
        let sound = self.sound.map(|(emoji, sound)| {
            div().flex().min_w_0().child(
                label_text(format!("{emoji} {sound}").into())
                    .id("media-sound")
                    .test_support()
                    .px(px(SPACE_SM))
                    .py(px(SPACE_XS))
                    .rounded(px(RADIUS_SM))
                    .bg(sem.role.surface)
                    .text_color(sem.role.text),
            )
        });
        let initials_from: SharedString = shown_name(&self.label).to_owned().into();
        let video = self.video.filter(|_| self.kind != MediaKind::Avatar);
        // A blank label is named "Unknown user" but draws no line or chip: an empty one would only
        // push the avatar off centre, or put an empty pill on the picture.
        let has_label = !self.label.trim().is_empty();
        let status = (!self.status.is_empty()).then(|| {
            div()
                .id("media-status")
                .test_support()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(SPACE_XS))
                .p(px(SPACE_XS))
                .rounded(px(RADIUS_SM))
                .bg(sem.role.surface)
                .text_color(sem.role.text)
                .children(self.status.iter().map(|mark| {
                    let icon = Icon::new(mark.icon()).size(ICON_SM);
                    let icon = if mark.danger() {
                        icon.color(sem.role.danger)
                    } else {
                        icon
                    };
                    tipped_mark(
                        SharedString::from(format!("media-mark-{}", mark.spoken())),
                        icon,
                        mark.label(),
                    )
                }))
        });

        // One row along the top, so nothing in it is drawn over anything else: the screen's
        // controls, the sound's chip, and the marks at the far end.
        let top = (!self.controls.is_empty() || sound.is_some() || status.is_some()).then(|| {
            div()
                .absolute()
                .top(px(SPACE_SM))
                .left(px(SPACE_SM))
                .right(px(SPACE_SM))
                .flex()
                .items_start()
                .gap(px(SPACE_XS))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(SPACE_XS))
                        .when(self.controls_wrap, |row| row.flex_wrap())
                        .children(
                            self.controls
                                .into_iter()
                                .map(|control| div().flex_none().child(control)),
                        )
                        .children(sound),
                )
                .children(status)
        });

        let watch = self.watch.filter(|_| video.is_none());
        let kind_icon = match self.kind {
            MediaKind::Screen => LoungeIcon::ScreenShare,
            _ => LoungeIcon::Video,
        };
        let body: AnyElement = match video {
            Some(build) => {
                let slot = VideoSlot {
                    fit: self.fit.unwrap_or(self.kind.fit()),
                    radius: px(RADIUS_CARD),
                    corners: behind,
                };
                div()
                    .absolute()
                    .inset_0()
                    .child(div().absolute().inset_0().child(build(slot)))
                    .child(corner_mask(behind))
                    .when(has_label, |body| {
                        body.child(
                            // Over video the label sits on its own opaque chip, so it reads on any
                            // picture.
                            div()
                                .absolute()
                                .left(px(SPACE_SM))
                                .bottom(px(SPACE_SM))
                                .right(px(SPACE_SM))
                                .flex()
                                .child(
                                    label_text(self.label.clone())
                                        .id("media-caption")
                                        .test_support()
                                        .px(px(SPACE_SM))
                                        .rounded(px(RADIUS_SM))
                                        .bg(sem.role.surface)
                                        .text_color(sem.role.text),
                                ),
                        )
                    })
                    .into_any_element()
            }
            None if watch.is_some() => {
                let (person, hint) = watch.unwrap_or_default();
                let file = self.avatar_file.clone();
                let ink = sem.role.text_secondary;
                let [xl, lg, md, named, small] = watch_tile_breakpoints();
                let steps = [xl, lg, md, named, small, 0.].map(|width| {
                    let step = watch_step(width);
                    let centre = div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .p(px(step.padding))
                        .min_w_0()
                        .child(
                            div()
                                .id(SharedString::from(format!(
                                    "media-watch-avatar-{}",
                                    step.avatar.name()
                                )))
                                .test_support()
                                .child(
                                    Avatar::new(person.clone())
                                        .size(step.avatar)
                                        .file(file.as_deref())
                                        .decorative(true),
                                ),
                        )
                        .when(step.name, |centre| {
                            centre.child(
                                div()
                                    .id("media-watch-name")
                                    .test_support()
                                    .flex()
                                    .items_center()
                                    .gap(px(SPACE_XS))
                                    .mt(px(SPACE_SM))
                                    .min_w_0()
                                    .max_w_full()
                                    .child(label_text(person.clone()))
                                    .child(
                                        div()
                                            .flex_none()
                                            .child(Icon::new(kind_icon).size(ICON_SM).color(ink)),
                                    ),
                            )
                        })
                        .when(step.hint, |centre| {
                            centre.child(
                                div()
                                    .id("media-watch-hint")
                                    .test_support()
                                    .mt(px(SPACE_XS))
                                    .min_w_0()
                                    .max_w_full()
                                    .child(label_text(hint.clone()).text_color(ink)),
                            )
                        });
                    (width, centre.into_any_element())
                });
                ByWidth {
                    steps: steps.into(),
                }
                .into_any_element()
            }
            None => {
                let [xl, lg, md] = media_tile_breakpoints();
                let steps = [xl, lg, md, 0.].map(|width| {
                    let step = media_step(width);
                    let centre = div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(SPACE_SM))
                        .p(px(step.padding))
                        .min_w_0()
                        .when(self.kind == MediaKind::Avatar, |centre| {
                            centre.child(
                                div()
                                    .id(SharedString::from(format!(
                                        "media-avatar-{}",
                                        step.avatar.name()
                                    )))
                                    .test_support()
                                    .child(
                                        Avatar::new(initials_from.clone())
                                            .size(step.avatar)
                                            .file(self.avatar_file.as_deref())
                                            .decorative(true),
                                    ),
                            )
                        })
                        .when(step.label && has_label, |centre| {
                            centre.child(
                                div()
                                    .id("media-label")
                                    .test_support()
                                    .min_w_0()
                                    .max_w_full()
                                    .child(label_text(self.label.clone())),
                            )
                        });
                    (width, centre.into_any_element())
                });
                ByWidth {
                    steps: steps.into(),
                }
                .into_any_element()
            }
        };

        let frame = div()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .rounded(px(RADIUS_CARD))
            .bg(stand_out_fill(&sem, on))
            .text_color(sem.role.text)
            // The frame is the stand-out fill of its layer; what is drawn on it (the
            // avatar) sits one layer over.
            .child(SurfaceScope::new(on.inside_fill(), body));
        // The frame clips the picture to the rounded corners. The speaking ring comes after it,
        // outside, so nothing in the tile (the corner masks) is ever painted over it; the focus
        // ring comes last.
        let mut parts: Vec<AnyElement> = vec![frame.into_any_element()];
        parts.extend(top.map(IntoElement::into_any_element));
        if self.speaking {
            parts.extend(ring(sem.role.positive, behind));
        }
        match self.press {
            Some(press) => {
                let focus = self
                    .focus
                    .unwrap_or_else(|| focus_handle(&self.id, window, cx));
                if shows_focus(&focus, window) {
                    // The speaking ring sits where the focus ring would: while speaking, the
                    // focus ring goes inside the edge, so both show.
                    let offset = if self.speaking {
                        -BORDER_FOCUS
                    } else {
                        BORDER_FOCUS_OFFSET
                    };
                    parts.push(focus_ring(&sem.roles, RADIUS_CARD, offset).into_any_element());
                }
                base::Button::new(self.id)
                    .track_focus(&focus)
                    .accessibility_label(name)
                    .relative()
                    .w_full()
                    .aspect_ratio(RATIO)
                    .rounded(px(RADIUS_CARD))
                    .cursor_pointer()
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        press(window, cx);
                    })
                    .children(parts)
                    .into_any_element()
            }
            None => div()
                .id(self.id)
                .test_support()
                .role(Role::Group)
                .aria_label(name)
                .relative()
                .w_full()
                .aspect_ratio(RATIO)
                .rounded(px(RADIUS_CARD))
                .children(parts)
                .into_any_element(),
        }
    }
}

/// The speaking ring, as Avatar's (a gap in the layer's colour, then the positive ring, outside
/// the box), but border-only: drawn over the tile, it covers nothing inside it.
fn ring(positive: Hsla, behind: Hsla) -> [AnyElement; 2] {
    [
        outset(BORDER_SELECTED, RADIUS_CARD)
            .border(px(BORDER_SELECTED))
            .border_color(behind)
            .into_any_element(),
        outset(BORDER_SELECTED * 2., RADIUS_CARD)
            .id("media-speaking-ring")
            .test_support()
            .border(px(BORDER_SELECTED))
            .border_color(positive)
            .into_any_element(),
    ]
}

/// Paints the layer's colour outside the tile's rounded corners, over the video: GPUI clips the
/// video to the tile's rectangle, not its rounded shape. A border whose inner edge is the tile's
/// outline, wide enough to reach the box's corners, clipped to the box by the frame.
fn corner_mask(behind: Hsla) -> Div {
    let width = (RADIUS_CARD * (std::f32::consts::SQRT_2 - 1.)).ceil() + 1.;
    outset(width, RADIUS_CARD)
        .border(px(width))
        .border_color(behind)
}

/// Lays out every step and draws only the first whose minimum width the laid-out width reaches
/// (the last otherwise). Steps go widest first. Fills its parent; each step positions itself.
struct ByWidth {
    steps: Vec<(f32, AnyElement)>,
}

impl ByWidth {
    fn pick(&self, width: f32) -> usize {
        self.steps
            .iter()
            .position(|(min, _)| width >= *min)
            .unwrap_or(self.steps.len().saturating_sub(1))
    }
}

impl IntoElement for ByWidth {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for ByWidth {
    type RequestLayoutState = ();
    type PrepaintState = Option<usize>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let children: Vec<LayoutId> = self
            .steps
            .iter_mut()
            .map(|(_, child)| child.request_layout(window, cx))
            .collect();
        let style = Style {
            position: Position::Absolute,
            size: size(relative(1.).into(), relative(1.).into()),
            ..Style::default()
        };
        (window.request_layout(style, children, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<usize> {
        if self.steps.is_empty() {
            return None;
        }
        // Steps not drawn are never prepainted, so they add no hitbox and no accessibility node.
        let shown = self.pick(f32::from(bounds.size.width));
        self.steps[shown].1.prepaint(window, cx);
        Some(shown)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        shown: &mut Option<usize>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(shown) = *shown {
            self.steps[shown].1.paint(window, cx);
        }
    }
}
