//! MediaTile's stories, under the web kit's ids (`KitMediaTile.stories.tsx`: `kit-media-tile--kinds`
//! is `Kinds`). A gradient stands in for a stream: the video slot paints it, as the call screen's
//! frames will. MediaViewer's stories follow (`kit-media-viewer--*`, as the web kit's
//! `KitMediaViewer.stories.tsx`), dark and light; the phone size of the UI review shows the narrow
//! layout.

use super::display::rgb_token;
use super::stories_lists_overlays::view;
use super::{
    MediaKind, MediaStatus, MediaTile, MediaViewer, MediaViewerItem, VideoFit, media_step,
};
use crate::stories::Story;
use crate::theme::{self, SemTheme, ThemeInput};
use gpui_kit::prelude::*;
use gpui_kit::*;
use image::{Frame, RgbaImage};
use semaphore_design::lounge::{LAYOUT_GUTTER, SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XL, TEXT_SMALL};
use semaphore_design::{Intensity, Mode};
use std::sync::Arc;

#[derive(Clone, Copy)]
enum Look {
    Dark,
    Light,
    Tinted,
}

impl Look {
    fn input(self) -> ThemeInput {
        match self {
            Look::Dark => ThemeInput::new(theme::DEFAULT_BASE, Mode::Dark, Intensity::Minimal),
            Look::Light => ThemeInput::new(theme::DEFAULT_BASE, Mode::Light, Intensity::Minimal),
            Look::Tinted => ThemeInput::new(rgb_token(0x0d9488), Mode::Dark, Intensity::Vibrant),
        }
    }
}

type Body = fn(&App) -> Vec<AnyElement>;

struct Stage {
    body: Body,
}

impl Render for Stage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem();
        div()
            .id("kit-stage")
            .size_full()
            .overflow_y_scroll()
            .bg(sem.role.ground)
            .text_color(sem.role.text)
            .font_family(theme::FONT_FAMILY)
            .p(px(LAYOUT_GUTTER))
            .flex()
            .flex_col()
            .gap(px(SPACE_XL))
            .children((self.body)(cx))
    }
}

macro_rules! story {
    ($name:literal, $look:expr, $body:expr $(,)?) => {
        Story::new($name, |_, _, cx| {
            theme::apply($look.input(), cx);
            cx.new(|_| Stage { body: $body }).into()
        })
    };
}

fn row(label: impl Into<SharedString>, cx: &App, children: Vec<AnyElement>) -> AnyElement {
    let sem = cx.sem();
    div()
        .flex()
        .flex_col()
        .gap(px(SPACE_SM))
        .child(
            div()
                .text_size(px(TEXT_SMALL.size))
                .line_height(px(TEXT_SMALL.line_height))
                .text_color(sem.role.text_secondary)
                .child(label.into()),
        )
        .children(children)
        .into_any_element()
}

/// Tiles side by side, sharing the row (`minmax(240px, 1fr)` on the web), wrapping.
fn grid(tiles: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_wrap()
        .gap(px(SPACE_LG))
        .w_full()
        .children(
            tiles
                .into_iter()
                .map(|tile| div().flex_1().min_w(px(240.)).p(px(4.)).child(tile)),
        )
        .into_any_element()
}

/// A box `width` px wide (at most the row) holding one tile, with room for the ring.
fn sized(width: f32, tile: impl IntoElement) -> AnyElement {
    div()
        .w(px(width))
        .max_w_full()
        .p(px(4.))
        .child(tile)
        .into_any_element()
}

/// A stand-in stream, painted square as real frames are: the tile clips and rounds it. A camera
/// is a 4:3 frame cropped to cover, so it is painted oversized past the tile's top and bottom (as
/// `VideoFrames::paint` does for `Fit::Cover`) and only the tile's corner masks round it. A screen
/// keeps its 4:3 frame whole, with bars.
fn fake_video(hue: f32, text: &'static str) -> impl FnOnce(super::VideoSlot) -> AnyElement {
    move |slot| {
        let picture = div()
            .bg(linear_gradient(
                135.,
                linear_color_stop(hsla(hue / 360., 0.6, 0.38, 1.), 0.),
                linear_color_stop(hsla(((hue + 60.) % 360.) / 360., 0.7, 0.22, 1.), 1.),
            ))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(20.))
            .text_color(hsla(0., 0., 1., 0.85))
            .child(text);
        match slot.fit {
            VideoFit::Cover => div()
                .size_full()
                .relative()
                .child(
                    picture
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(relative(-0.17))
                        .bottom(relative(-0.17)),
                )
                .into_any_element(),
            VideoFit::Contain => div()
                .size_full()
                .flex()
                .justify_center()
                .bg(black())
                .child(picture.h_full().aspect_ratio(4. / 3.))
                .into_any_element(),
        }
    }
}

fn tile(id: &'static str, label: &'static str, kind: MediaKind) -> MediaTile {
    MediaTile::new(id, label, kind)
}

fn with_video(id: &'static str, label: &'static str, kind: MediaKind, hue: f32) -> MediaTile {
    tile(id, label, kind).video(fake_video(hue, label))
}

fn any(element: impl IntoElement) -> AnyElement {
    element.into_any_element()
}

fn kinds_body(cx: &App) -> Vec<AnyElement> {
    vec![
        row(
            "With video: a shared screen, a camera",
            cx,
            vec![grid(vec![
                any(with_video(
                    "v-screen",
                    "dropbear's screen",
                    MediaKind::Screen,
                    200.,
                )),
                any(with_video("v-camera", "pri", MediaKind::Camera, 320.)),
            ])],
        ),
        row(
            "No video: avatar, camera and screen show the label",
            cx,
            vec![grid(vec![
                any(tile("n-avatar", "aiko", MediaKind::Avatar)),
                any(tile("n-camera", "kwam3", MediaKind::Camera)),
                any(tile("n-screen", "alexk's screen", MediaKind::Screen)),
            ])],
        ),
    ]
}

fn speaking_body(cx: &App) -> Vec<AnyElement> {
    vec![row(
        "Speaking: the ring, on a camera, a screen and an avatar",
        cx,
        vec![grid(vec![
            any(with_video("s-camera", "dropbear", MediaKind::Camera, 140.).speaking(true)),
            any(with_video("s-screen", "pri's screen", MediaKind::Screen, 30.).speaking(true)),
            any(tile("s-avatar", "dropbear", MediaKind::Avatar).speaking(true)),
        ])],
    )]
}

fn sound_body(cx: &App) -> Vec<AnyElement> {
    vec![row(
        "Playing a soundboard sound: with an emoji, without one, a long name beside the status marks",
        cx,
        vec![grid(vec![
            any(with_video("p-camera", "dropbear", MediaKind::Camera, 140.)
                .sound(Some("\u{1f4ef}"), "Airhorn")),
            any(tile("p-avatar", "pri", MediaKind::Avatar).sound(None, "Bruh")),
            any(tile("p-long", "dropbear", MediaKind::Avatar)
                .sound(
                    Some("\u{1f3ba}"),
                    "A sound with a really long name that goes on and on",
                )
                .status([MediaStatus::ServerMuted, MediaStatus::Deafened])),
            any(tile("p-replay", "dropbear", MediaKind::Avatar)
                .status([MediaStatus::Muted, MediaStatus::Replay])),
        ])],
    )]
}

fn speaking_cropped_body(cx: &App) -> Vec<AnyElement> {
    vec![row(
        "Speaking over a cropped 4:3 camera painted past the tile: the corner masks round it and the ring stays whole",
        cx,
        vec![
            div()
                .flex()
                .flex_wrap()
                .gap(px(SPACE_LG))
                .child(sized(
                    480.,
                    with_video("c-loud", "dropbear", MediaKind::Camera, 140.).speaking(true),
                ))
                .child(sized(
                    480.,
                    with_video("c-quiet", "pri", MediaKind::Camera, 320.),
                ))
                .into_any_element(),
        ],
    )]
}

fn blank_body(cx: &App) -> Vec<AnyElement> {
    vec![row(
        "A blank label: the tile is named \"Unknown user\", the avatar shows its initials, no line under it and no chip over video",
        cx,
        vec![grid(vec![
            any(tile("b-avatar", " ", MediaKind::Avatar)),
            any(tile("b-camera", "", MediaKind::Camera)),
            any(tile("b-video", "", MediaKind::Camera).video(fake_video(250., "video"))),
        ])],
    )]
}

fn long_label_body(_: &App) -> Vec<AnyElement> {
    const LONG: &str = "Squad Up: dropbear with an extremely long display name";
    vec![
        div()
            .flex()
            .flex_col()
            .gap(px(SPACE_LG))
            .child(sized(
                200.,
                tile("l-camera", LONG, MediaKind::Camera).video(fake_video(90., "camera")),
            ))
            .child(sized(200., tile("l-avatar", LONG, MediaKind::Avatar)))
            .into_any_element(),
    ]
}

/// Watch tiles, pressable, from wide to the smallest: the hint goes, then the name.
fn watch_body(_: &App) -> Vec<AnyElement> {
    let watch = |id: &'static str, person: &'static str, kind: MediaKind| {
        tile(id, "Watch their stream", kind)
            .watch(person, "Click to watch")
            .on_press(|_, _| {})
    };
    vec![
        div()
            .flex()
            .flex_wrap()
            .gap(px(SPACE_LG))
            .child(sized(320., watch("w-wide", "Maya Chen", MediaKind::Screen)))
            .child(sized(
                240.,
                watch("w-camera", "Tobias Weber", MediaKind::Camera),
            ))
            .child(sized(
                240.,
                watch(
                    "w-long",
                    "Squad Up: dropbear with an extremely long display name",
                    MediaKind::Screen,
                ),
            ))
            .child(sized(
                150.,
                watch("w-small", "Priya Raman", MediaKind::Camera),
            ))
            .child(sized(
                120.,
                watch("w-strip", "Lucas Moreau", MediaKind::Screen),
            ))
            .child(sized(72., watch("w-tiny", "Ana Souza", MediaKind::Camera)))
            .into_any_element(),
    ]
}

fn sizes_body(cx: &App) -> Vec<AnyElement> {
    let mut rows: Vec<AnyElement> = [120., 160., 180., 220.]
        .into_iter()
        .enumerate()
        .map(|(index, width)| {
            let step = media_step(width);
            let step = format!(
                "{} avatar, padding {}{}",
                step.avatar.name(),
                step.padding,
                if step.label { "" } else { ", no name under it" }
            );
            row(
                format!("{width} px wide: {step}"),
                cx,
                vec![
                    div()
                        .flex()
                        .gap(px(SPACE_MD))
                        .child(sized(
                            width,
                            MediaTile::new(("sz-avatar", index), "dropbear", MediaKind::Avatar),
                        ))
                        .child(sized(
                            width,
                            MediaTile::new(("sz-camera", index), "pri", MediaKind::Camera)
                                .video(fake_video(200., "pri")),
                        ))
                        .into_any_element(),
                ],
            )
        })
        .collect();
    rows.push(row(
        "Full width",
        cx,
        vec![
            div()
                .w_full()
                .p(px(4.))
                .child(tile("sz-full", "dropbear", MediaKind::Avatar))
                .into_any_element(),
        ],
    ));
    rows
}

fn phone_pair_body(_: &App) -> Vec<AnyElement> {
    let pair = |a: MediaTile, b: MediaTile| {
        div()
            .flex()
            .gap(px(SPACE_MD))
            .w_full()
            .child(div().flex_1().min_w_0().p(px(4.)).child(a))
            .child(div().flex_1().min_w_0().p(px(4.)).child(b))
    };
    vec![
        div()
            .flex()
            .flex_col()
            .gap(px(SPACE_MD))
            .w_full()
            .child(pair(
                tile("p-1", "dropbear", MediaKind::Avatar).speaking(true),
                tile("p-2", "Squad Up: pri", MediaKind::Avatar),
            ))
            .child(pair(
                with_video("p-3", "aiko", MediaKind::Camera, 30.),
                tile("p-4", "kwam3", MediaKind::Avatar),
            ))
            .into_any_element(),
    ]
}

// ---------------------------------------------------------------------------------------------
// MediaViewer

/// A stand-in photo: a sky-to-ground gradient with a disc, so a fit and a crop both show (BGRA
/// frames, as the decoder hands them over).
fn photo(width: u32, height: u32, sky: [u8; 3], ground: [u8; 3]) -> ImageSource {
    let buffer = RgbaImage::from_fn(width, height, |x, y| {
        let (fx, fy) = (x as f32 / width as f32, y as f32 / height as f32);
        let (dx, dy) = (fx - 0.65, fy - 0.35);
        if dx * dx + dy * dy < 0.012 {
            return image::Rgba([0x66, 0xd9, 0xf5, 255]);
        }
        let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * fy) as u8;
        image::Rgba([
            mix(sky[2], ground[2]),
            mix(sky[1], ground[1]),
            mix(sky[0], ground[0]),
            255,
        ])
    });
    ImageSource::Render(Arc::new(RenderImage::new(vec![Frame::new(buffer)])))
}

fn viewer_set() -> Vec<MediaViewerItem> {
    vec![
        MediaViewerItem::new("beach.jpg").src(photo(
            960,
            640,
            [0x4a, 0x90, 0xd9],
            [0xe8, 0xd0, 0x9a],
        )),
        MediaViewerItem::new("tower.png").src(photo(
            480,
            720,
            [0x30, 0x20, 0x60],
            [0xd0, 0x60, 0x50],
        )),
        MediaViewerItem::new("lake.jpg").src(photo(
            800,
            800,
            [0x60, 0xb0, 0x90],
            [0x20, 0x50, 0x60],
        )),
        MediaViewerItem::new("panorama.jpg").src(photo(
            1600,
            500,
            [0xd0, 0x80, 0x40],
            [0x30, 0x30, 0x50],
        )),
        MediaViewerItem::new("night.png").src(photo(
            900,
            600,
            [0x10, 0x10, 0x30],
            [0x40, 0x20, 0x50],
        )),
    ]
}

fn viewer(
    items: Vec<MediaViewerItem>,
    index: usize,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let _ = (window, cx);
    div()
        .size_full()
        .child(
            MediaViewer::new("story-viewer", items, index)
                .on_index_change(|_, _, _| {})
                .on_download(|_, _, _| {}),
        )
        .into_any_element()
}

fn viewer_first(window: &mut Window, cx: &mut App) -> AnyElement {
    viewer(viewer_set(), 0, window, cx)
}

fn viewer_middle(window: &mut Window, cx: &mut App) -> AnyElement {
    viewer(viewer_set(), 2, window, cx)
}

fn viewer_last(window: &mut Window, cx: &mut App) -> AnyElement {
    viewer(viewer_set(), 4, window, cx)
}

fn viewer_single(window: &mut Window, cx: &mut App) -> AnyElement {
    viewer(viewer_set().into_iter().take(1).collect(), 0, window, cx)
}

fn viewer_loading(window: &mut Window, cx: &mut App) -> AnyElement {
    let mut items = viewer_set();
    items[1] = MediaViewerItem::new("tower.png");
    viewer(items, 1, window, cx)
}

fn viewer_failed(window: &mut Window, cx: &mut App) -> AnyElement {
    let mut items = viewer_set();
    items[1] = MediaViewerItem::new("tower.png").failed(true);
    viewer(items, 1, window, cx)
}

fn viewer_long_name(window: &mut Window, cx: &mut App) -> AnyElement {
    let mut items = viewer_set();
    items[1] = MediaViewerItem::new(
        "holiday-in-the-mountains-with-everyone-IMG_20261219_184512_final_v2_really-final.png",
    )
    .src(photo(480, 720, [0x30, 0x20, 0x60], [0xd0, 0x60, 0x50]));
    viewer(items, 1, window, cx)
}

fn viewer_narrow(window: &mut Window, cx: &mut App) -> AnyElement {
    // A wide picture and a long name in the middle of the set: the buttons overlay its edges.
    let mut items = viewer_set();
    items[3] = MediaViewerItem::new("panorama-from-the-top-of-the-hill.jpg").src(photo(
        1600,
        500,
        [0xd0, 0x80, 0x40],
        [0x30, 0x30, 0x50],
    ));
    viewer(items, 3, window, cx)
}

fn viewer_stories() -> Vec<Story> {
    macro_rules! viewer_story {
        ($name:literal, $mode:expr, $body:expr) => {
            Story::new($name, |_, _, cx| {
                view($mode, cx, |window, cx| $body(window, cx))
            })
        };
    }
    vec![
        viewer_story!("kit-media-viewer--first", Mode::Dark, viewer_first),
        viewer_story!("kit-media-viewer--first-light", Mode::Light, viewer_first),
        viewer_story!("kit-media-viewer--middle", Mode::Dark, viewer_middle),
        viewer_story!("kit-media-viewer--middle-light", Mode::Light, viewer_middle),
        viewer_story!("kit-media-viewer--last", Mode::Dark, viewer_last),
        viewer_story!("kit-media-viewer--last-light", Mode::Light, viewer_last),
        viewer_story!("kit-media-viewer--single", Mode::Dark, viewer_single),
        viewer_story!("kit-media-viewer--single-light", Mode::Light, viewer_single),
        viewer_story!("kit-media-viewer--loading", Mode::Dark, viewer_loading),
        viewer_story!(
            "kit-media-viewer--loading-light",
            Mode::Light,
            viewer_loading
        ),
        viewer_story!("kit-media-viewer--failed", Mode::Dark, viewer_failed),
        viewer_story!("kit-media-viewer--failed-light", Mode::Light, viewer_failed),
        viewer_story!("kit-media-viewer--long-name", Mode::Dark, viewer_long_name),
        viewer_story!(
            "kit-media-viewer--long-name-light",
            Mode::Light,
            viewer_long_name
        ),
        viewer_story!("kit-media-viewer--narrow", Mode::Dark, viewer_narrow),
        viewer_story!("kit-media-viewer--narrow-light", Mode::Light, viewer_narrow),
    ]
}

pub fn stories() -> Vec<Story> {
    use Look::{Dark, Light, Tinted};
    vec![
        story!("kit-media-tile--kinds", Dark, kinds_body),
        story!("kit-media-tile--kinds-light", Light, kinds_body),
        story!("kit-media-tile--kinds-tinted", Tinted, kinds_body),
        story!("kit-media-tile--speaking", Dark, speaking_body),
        story!("kit-media-tile--speaking-light", Light, speaking_body),
        story!("kit-media-tile--sound", Dark, sound_body),
        story!("kit-media-tile--sound-light", Light, sound_body),
        story!(
            "kit-media-tile--speaking-cropped",
            Dark,
            speaking_cropped_body
        ),
        story!(
            "kit-media-tile--speaking-cropped-light",
            Light,
            speaking_cropped_body
        ),
        story!("kit-media-tile--blank-label", Dark, blank_body),
        story!("kit-media-tile--blank-label-light", Light, blank_body),
        story!("kit-media-tile--long-label", Dark, long_label_body),
        story!("kit-media-tile--long-label-light", Light, long_label_body),
        story!("kit-media-tile--small-tiles", Dark, sizes_body),
        story!("kit-media-tile--small-tiles-light", Light, sizes_body),
        story!("kit-media-tile--phone-pair", Dark, phone_pair_body),
        story!("kit-media-tile--watch", Dark, watch_body),
        story!("kit-media-tile--watch-light", Light, watch_body),
    ]
    .into_iter()
    .chain(viewer_stories())
    .collect()
}
