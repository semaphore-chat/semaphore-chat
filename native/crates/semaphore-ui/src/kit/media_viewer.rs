//! MediaViewer: a message's pictures one at a time, filling the window. The native side of
//! `frontend/src/kit/overlays/MediaViewer.tsx` and its guide entry.
//!
//! The name and "2 of 5" sit on top with Download and Close, the picture takes the rest, and
//! Previous and Next overlay its sides. Left and Right step; there is no wrap, so at an end that
//! button stays (unavailable, still focusable) and the key does nothing. One picture draws no
//! counter and no buttons. It is a modal on the window's overlay stack, as Dialog is: focus starts
//! on Close, is held inside, and goes back to what opened it. Escape, Close and a press beside the
//! picture ask to close; a press on the picture does not.

use super::behaviour::LayerKind;
use super::modal::{ModalAlign, ModalClose, ModalReason, modal};
use super::overlays::type_text;
use super::sheet::SheetCloseReason;
use super::{Icon, IconButton, IconButtonVariant, IconSize, Spinner, ValueAction};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::LoungeIcon;
use semaphore_design::chat::strip_bidi;
use semaphore_design::lounge::{self as t, ICON_LG, SPACE_LG, SPACE_SM};
use std::rc::Rc;

/// Why a [`MediaViewer`] asks to close (the sheet's reasons: Escape, a press beside the picture as
/// `Scrim`, Close as `Button`, and its parent layer closing).
pub type MediaViewerCloseReason = SheetCloseReason;

/// One picture of the set.
#[derive(Clone)]
pub struct MediaViewerItem {
    /// The file's name: the viewer's heading.
    pub name: SharedString,
    /// The full-size picture. `None` while it is not known (and not `failed`): a spinner shows.
    pub src: Option<ImageSource>,
    /// The picture could not be loaded: "Couldn't load the picture"; stepping still works.
    pub failed: bool,
}

impl MediaViewerItem {
    pub fn new(name: impl Into<SharedString>) -> Self {
        Self {
            name: name.into(),
            src: None,
            failed: false,
        }
    }

    pub fn src(mut self, src: ImageSource) -> Self {
        self.src = Some(src);
        self
    }

    pub fn failed(mut self, failed: bool) -> Self {
        self.failed = failed;
        self
    }
}

/// The picture a step lands on: `None` at an end (no wrap) or when `index` is not in the set.
pub(crate) fn step_target(index: usize, count: usize, forward: bool) -> Option<usize> {
    if index >= count {
        return None;
    }
    if forward {
        (index + 1 < count).then_some(index + 1)
    } else {
        index.checked_sub(1)
    }
}

/// "2 of 5", for a set of more than one.
pub(crate) fn counter_text(index: usize, count: usize) -> Option<String> {
    (count > 1).then(|| format!("{} of {count}", index + 1))
}

/// A message's pictures, one at a time, filling the window. Controlled: the owner holds the set
/// and the index, and removes the viewer when it asks to close.
#[derive(IntoElement)]
pub struct MediaViewer {
    id: ElementId,
    items: Vec<MediaViewerItem>,
    index: usize,
    downloading: bool,
    on_index_change: Option<ValueAction<usize>>,
    on_close: Option<ValueAction<MediaViewerCloseReason>>,
    on_download: Option<ValueAction<usize>>,
}

impl MediaViewer {
    /// `id` keys the viewer's focus state. `index` is clamped into the set.
    pub fn new(id: impl Into<ElementId>, items: Vec<MediaViewerItem>, index: usize) -> Self {
        Self {
            id: id.into(),
            items,
            index,
            downloading: false,
            on_index_change: None,
            on_close: None,
            on_download: None,
        }
    }

    /// Previous or Next (the buttons, Left and Right) asked for another picture.
    pub fn on_index_change(
        mut self,
        handler: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_index_change = Some(Rc::new(handler));
        self
    }

    /// Escape, a press beside the picture, Close, or the layer it opened from closing.
    pub fn on_close(
        mut self,
        handler: impl Fn(MediaViewerCloseReason, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    /// A Download button for the picture showing (its index).
    pub fn on_download(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_download = Some(Rc::new(handler));
        self
    }

    /// The download is on its way: Download is busy (still focusable).
    pub fn downloading(mut self, downloading: bool) -> Self {
        self.downloading = downloading;
        self
    }
}

/// Calls `step` for the picture `forward` or back from `index`, if there is one.
fn step(
    on_change: &Option<ValueAction<usize>>,
    index: usize,
    count: usize,
    forward: bool,
    window: &mut Window,
    cx: &mut App,
) {
    if let (Some(change), Some(next)) = (on_change, step_target(index, count, forward)) {
        change(next, window, cx);
    }
}

impl RenderOnce for MediaViewer {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let sem = cx.sem().clone();
        let MediaViewer {
            id,
            items,
            index,
            downloading,
            on_index_change,
            on_close,
            on_download,
        } = self;
        let count = items.len();
        let at = index.min(count.saturating_sub(1));
        let item = items.get(at).cloned();
        // Bidi controls in a file name would reorder what is drawn around it (as the web's does).
        let name: SharedString = item
            .as_ref()
            .map(|item| strip_bidi(&item.name).into())
            .unwrap_or_default();
        let many = count > 1;
        let modal_close: Option<ModalClose> = on_close.clone().map(|close| {
            Rc::new(
                move |reason: ModalReason, window: &mut Window, cx: &mut App| {
                    let reason = match reason {
                        ModalReason::Escape => SheetCloseReason::Escape,
                        ModalReason::Scrim => SheetCloseReason::Scrim,
                        ModalReason::ParentClosed => SheetCloseReason::ParentClosed,
                    };
                    close(reason, window, cx)
                },
            ) as ModalClose
        });
        modal(
            id,
            name.clone(),
            LayerKind::Dialog,
            ModalAlign::Fill,
            true,
            modal_close,
            window,
            cx,
            move |first| {
                let close_button = IconButton::new("media-viewer-close", LoungeIcon::X, "Close")
                    .on_click({
                        let on_close = on_close.clone();
                        move |_, window, cx| {
                            if let Some(close) = &on_close {
                                close(SheetCloseReason::Button, window, cx);
                            }
                        }
                    });
                let failed_view = {
                    let ink = sem.role.text_secondary;
                    move || {
                        div()
                            .id("media-viewer-failed")
                            .test_support()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(SPACE_SM))
                            .text_color(ink)
                            .child(Icon::new(LoungeIcon::Image).size(ICON_LG))
                            .child(type_text(t::TEXT_META, "Couldn't load the picture"))
                            .into_any_element()
                    }
                };
                let content = match &item {
                    None => None,
                    Some(item) if item.failed => Some(failed_view()),
                    Some(item) => Some(match &item.src {
                        Some(src) => picture(src.clone(), name.clone(), failed_view),
                        None => Spinner::new("media-viewer-loading")
                            .size(IconSize::Lg)
                            .label(format!("Loading {name}"))
                            .into_any_element(),
                    }),
                };
                let side = |id: &'static str, icon, label: &'static str, forward: bool| {
                    let target = step_target(at, count, forward);
                    let on_change = on_index_change.clone();
                    IconButton::new(id, icon, label)
                        .variant(IconButtonVariant::Soft)
                        // At an end the button stays, so focus on it is never dropped.
                        .unavailable(target.is_none())
                        .on_click(move |_, window, cx| {
                            step(&on_change, at, count, forward, window, cx)
                        })
                };
                // The slot centres its button down the stage; only the button's own box takes a press,
                // so one above or below it still closes (the web's `Side`).
                let swallow = |slot: Div, button: IconButton| {
                    slot.flex()
                        .items_center()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .child(
                            div()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .child(button),
                        )
                };
                let bar = div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(SPACE_SM))
                    .min_w_0()
                    .py(px(SPACE_SM))
                    .pl(px(SPACE_LG))
                    .pr(px(SPACE_SM))
                    .child(
                        type_text(t::TEXT_BODY_STRONG, name.clone())
                            .id("media-viewer-title")
                            .test_support()
                            .role(Role::Heading)
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .children(counter_text(at, count).map(|text| {
                        type_text(t::TEXT_META, text)
                            .id("media-viewer-count")
                            .test_support()
                            .flex_none()
                            .text_color(sem.role.text_secondary)
                    }))
                    .children(on_download.clone().map(|download| {
                        IconButton::new(
                            "media-viewer-download",
                            LoungeIcon::Download,
                            format!("Download {name}"),
                        )
                        .loading(downloading)
                        .on_click(move |_, window, cx| download(at, window, cx))
                    }))
                    .child(
                        div()
                            .flex_none()
                            .track_focus(first)
                            .tab_group()
                            .child(close_button),
                    );
                let stage = div()
                    .id("media-viewer-stage")
                    .test_support()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(SPACE_SM))
                    .on_click({
                        let on_close = on_close.clone();
                        move |_, window, cx| {
                            if let Some(close) = &on_close {
                                close(SheetCloseReason::Scrim, window, cx);
                            }
                        }
                    })
                    .children(content)
                    .when(many, |stage| {
                        stage
                            .child(swallow(
                                div().left(px(SPACE_SM)),
                                side(
                                    "media-viewer-prev",
                                    LoungeIcon::ChevronLeft,
                                    "Previous picture",
                                    false,
                                ),
                            ))
                            .child(swallow(
                                div().right(px(SPACE_SM)),
                                side(
                                    "media-viewer-next",
                                    LoungeIcon::ChevronRight,
                                    "Next picture",
                                    true,
                                ),
                            ))
                    });
                let on_change = on_index_change.clone();
                div()
                    .id("media-viewer")
                    .test_support()
                    .aria_label(name.clone())
                    .occlude()
                    .size_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .bg(sem.role.ground)
                    .text_color(sem.role.text)
                    .on_key_down(move |event, window, cx| {
                        if event.keystroke.modifiers.modified() {
                            return;
                        }
                        let forward = match event.keystroke.key.as_str() {
                            "right" => true,
                            "left" => false,
                            _ => return,
                        };
                        cx.stop_propagation();
                        step(&on_change, at, count, forward, window, cx);
                    })
                    .child(bar)
                    .child(stage)
                    .into_any_element()
            },
        )
    }
}

/// The picture, as large as fits the stage and never larger than its own size. The box is the
/// fitted size, so a press in the empty band beside it is not a press on it (an `img` sizes each
/// side on its own, which leaves a box wider or taller than what is painted). A source whose size
/// is not known up front (not an image already decoded) keeps the `img`'s own sizing.
fn picture(
    src: ImageSource,
    label: SharedString,
    failed: impl Fn() -> AnyElement + 'static,
) -> AnyElement {
    let natural = match &src {
        ImageSource::Render(image) => {
            let natural = image.size(0);
            Some(size(natural.width.0 as f32, natural.height.0 as f32))
        }
        _ => None,
    };
    let framed =
        move |fitted: Option<Size<Pixels>>| frame(src, label, failed, fitted).into_any_element();
    match natural {
        Some(natural) if natural.width > 0. && natural.height > 0. => Fitted {
            natural,
            build: Some(Box::new(move |fitted| framed(Some(fitted)))),
            child: None,
        }
        .into_any_element(),
        _ => framed(None),
    }
}

/// The picture's frame: the image role and the file's name (gpui leaves an element without a role
/// out of the accessibility tree), sized to `fitted` when it is known.
fn frame(
    src: ImageSource,
    label: SharedString,
    failed: impl Fn() -> AnyElement + 'static,
    fitted: Option<Size<Pixels>>,
) -> impl IntoElement {
    let picture = img(src)
        .object_fit(ObjectFit::Contain)
        .with_fallback(failed)
        .max_w_full()
        .max_h_full();
    div()
        .id("media-viewer-picture")
        .test_support()
        .role(Role::Image)
        .aria_label(label)
        .when_some(fitted, |frame, fitted| {
            frame.w(fitted.width).h(fitted.height)
        })
        // A press on the picture is not a press beside it.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(match fitted {
            Some(_) => picture.size_full(),
            None => picture,
        })
}

/// The largest size inside `room` that keeps `natural`'s shape, never above `natural`.
fn fit(natural: Size<f32>, room: Size<f32>) -> Size<f32> {
    let scale = (room.width / natural.width)
        .min(room.height / natural.height)
        .min(1.);
    size(natural.width * scale, natural.height * scale)
}

/// Fills its parent and lays its child out at the fitted size, centred, once the room is known.
struct Fitted {
    natural: Size<f32>,
    build: Option<Box<dyn FnOnce(Size<Pixels>) -> AnyElement>>,
    child: Option<AnyElement>,
}

impl IntoElement for Fitted {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Fitted {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
        let style = Style {
            size: size(relative(1.).into(), relative(1.).into()),
            ..Style::default()
        };
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let room = size(f32::from(bounds.size.width), f32::from(bounds.size.height));
        let fitted = fit(self.natural, room);
        let fitted = size(px(fitted.width), px(fitted.height));
        let Some(build) = self.build.take() else {
            return;
        };
        let mut child = build(fitted);
        let origin = bounds.origin
            + point(
                (bounds.size.width - fitted.width) / 2.,
                (bounds.size.height - fitted.height) / 2.,
            );
        child.prepaint_as_root(
            origin,
            size(
                AvailableSpace::Definite(fitted.width),
                AvailableSpace::Definite(fitted.height),
            ),
            window,
            cx,
        );
        self.child = Some(child);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(child) = &mut self.child {
            child.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::{BehaviourRoot, Button};
    use core::prelude::v1::test;
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use image::{Frame, RgbaImage};
    use std::cell::RefCell;
    use std::sync::Arc;

    #[test]
    fn a_step_stops_at_both_ends_and_never_wraps() {
        assert_eq!(step_target(0, 3, false), None);
        assert_eq!(step_target(0, 3, true), Some(1));
        assert_eq!(step_target(1, 3, false), Some(0));
        assert_eq!(step_target(1, 3, true), Some(2));
        assert_eq!(step_target(2, 3, true), None);
        assert_eq!(step_target(2, 3, false), Some(1));
        assert_eq!(step_target(0, 1, true), None);
        assert_eq!(step_target(0, 1, false), None);
        assert_eq!(step_target(0, 0, true), None);
        assert_eq!(step_target(7, 3, false), None, "an index outside the set");
    }

    #[test]
    fn the_counter_is_for_more_than_one_picture() {
        assert_eq!(counter_text(0, 1), None);
        assert_eq!(counter_text(0, 0), None);
        assert_eq!(counter_text(1, 5).as_deref(), Some("2 of 5"));
        assert_eq!(counter_text(4, 5).as_deref(), Some("5 of 5"));
    }

    fn picture(width: u32, height: u32) -> ImageSource {
        let buffer = RgbaImage::from_pixel(width, height, image::Rgba([0x30, 0x60, 0x90, 255]));
        ImageSource::Render(Arc::new(RenderImage::new(vec![Frame::new(buffer)])))
    }

    fn sized(name: &str, width: u32, height: u32) -> MediaViewerItem {
        MediaViewerItem::new(name.to_owned()).src(picture(width, height))
    }

    fn ready(name: &str) -> MediaViewerItem {
        MediaViewerItem::new(name.to_owned()).src(picture(64, 48))
    }

    /// The owner of a viewer, as the app's root is: it holds the set and the index, and logs what
    /// the viewer asks.
    struct Harness {
        open: bool,
        index: usize,
        items: Vec<MediaViewerItem>,
        log: Rc<RefCell<Vec<String>>>,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let this = cx.entity();
            let (log, index) = (self.log.clone(), self.index);
            let page = div()
                .size_full()
                .child(Button::new("opener", "Open").on_click({
                    let this = this.clone();
                    move |_, _, cx| {
                        this.update(cx, |harness, cx| {
                            harness.open = true;
                            cx.notify();
                        })
                    }
                }));
            let viewer = self.open.then(|| {
                MediaViewer::new("viewer", self.items.clone(), index)
                    .on_index_change({
                        let (this, log) = (this.clone(), log.clone());
                        move |next, _, cx| {
                            log.borrow_mut().push(format!("index {next}"));
                            this.update(cx, |harness, cx| {
                                harness.index = next;
                                cx.notify();
                            })
                        }
                    })
                    .on_close({
                        let (this, log) = (this.clone(), log.clone());
                        move |reason, _, cx| {
                            log.borrow_mut().push(format!("close {reason:?}"));
                            this.update(cx, |harness, cx| {
                                harness.open = false;
                                cx.notify();
                            })
                        }
                    })
                    .on_download({
                        let log = log.clone();
                        move |at, _, _| log.borrow_mut().push(format!("download {at}"))
                    })
            });
            BehaviourRoot::new(div().size_full().child(page).children(viewer))
        }
    }

    type Opened<'a> = (
        Entity<Harness>,
        &'a mut VisualTestContext,
        Rc<RefCell<Vec<String>>>,
    );

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }

    fn start(
        cx: &mut TestAppContext,
        width: f32,
        items: Vec<MediaViewerItem>,
        index: usize,
    ) -> Opened<'_> {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            crate::kit::set_reduced_motion(true, cx);
        });
        let log: Rc<RefCell<Vec<String>>> = Rc::default();
        let shared = log.clone();
        let (harness, cx) = cx.add_window_view(move |_, _| Harness {
            open: false,
            index,
            items,
            log: shared,
        });
        cx.update(|window, _| window.resize(size(px(width), px(600.))));
        draw(cx);
        // The opener has focus, as the control that opened the viewer does; then Open.
        cx.update(|window, _| window.activate_window());
        cx.update(|window, cx| window.click("opener", cx));
        draw(cx);
        draw(cx);
        (harness, cx, log)
    }

    fn press(cx: &mut VisualTestContext, key: &str) {
        cx.update(|window, cx| window.press(key, cx));
        draw(cx);
        draw(cx);
    }

    fn click(cx: &mut VisualTestContext, id: &'static str) {
        cx.update(|window, cx| window.click(id, cx));
        draw(cx);
        draw(cx);
    }

    fn focused(cx: &mut VisualTestContext, id: &'static str) -> bool {
        cx.update(|window, _| {
            window
                .try_find(id)
                .is_some_and(|node| node.focused() == Some(true))
        })
    }

    fn present(cx: &mut VisualTestContext, id: &'static str) -> bool {
        cx.update(|window, _| window.try_find(id).is_some())
    }

    fn logged(log: &Rc<RefCell<Vec<String>>>) -> Vec<String> {
        log.borrow().clone()
    }

    fn five() -> Vec<MediaViewerItem> {
        ["a.png", "b.png", "c.png", "d.png", "e.png"]
            .into_iter()
            .map(ready)
            .collect()
    }

    #[gpui_kit::test]
    fn the_arrow_keys_step_and_the_counter_follows(cx: &mut TestAppContext) {
        let (harness, cx, log) = start(cx, 900., five(), 1);
        assert!(present(cx, "media-viewer"));
        press(cx, "right");
        press(cx, "right");
        press(cx, "left");
        assert_eq!(logged(&log), ["index 2", "index 3", "index 2"]);
        assert_eq!(harness.read_with(cx, |h, _| h.index), 2);
        // Another key does nothing.
        press(cx, "down");
        assert_eq!(logged(&log).len(), 3);
    }

    #[gpui_kit::test]
    fn at_the_first_picture_previous_is_unavailable_and_left_does_nothing(cx: &mut TestAppContext) {
        let (_, cx, log) = start(cx, 900., five(), 0);
        assert!(present(cx, "media-viewer-prev"), "the button stays");
        press(cx, "left");
        click(cx, "media-viewer-prev");
        assert!(logged(&log).is_empty(), "{:?}", logged(&log));
        assert!(
            present(cx, "media-viewer"),
            "a press on it never closes the viewer"
        );
        click(cx, "media-viewer-next");
        assert_eq!(logged(&log), ["index 1"]);
    }

    #[gpui_kit::test]
    fn at_the_last_picture_next_is_unavailable_and_right_does_nothing(cx: &mut TestAppContext) {
        let (_, cx, log) = start(cx, 900., five(), 4);
        assert!(present(cx, "media-viewer-next"), "the button stays");
        press(cx, "right");
        click(cx, "media-viewer-next");
        assert!(logged(&log).is_empty(), "{:?}", logged(&log));
        assert!(present(cx, "media-viewer"));
        click(cx, "media-viewer-prev");
        assert_eq!(logged(&log), ["index 3"]);
    }

    #[gpui_kit::test]
    fn one_picture_has_no_counter_and_no_buttons(cx: &mut TestAppContext) {
        let (_, cx, log) = start(cx, 900., vec![ready("only.png")], 0);
        assert!(present(cx, "media-viewer-title"));
        assert!(!present(cx, "media-viewer-count"));
        assert!(!present(cx, "media-viewer-prev"));
        assert!(!present(cx, "media-viewer-next"));
        press(cx, "left");
        press(cx, "right");
        assert!(logged(&log).is_empty());
        assert!(present(cx, "media-viewer-close"), "Close stays");
    }

    #[gpui_kit::test]
    fn a_press_on_the_picture_stays_and_one_beside_it_closes(cx: &mut TestAppContext) {
        let (_, cx, log) = start(cx, 900., five(), 1);
        let (picture, stage) = cx.update(|window, _| {
            (
                window.find("media-viewer-picture").bounds(),
                window.find("media-viewer-stage").bounds(),
            )
        });
        assert!(
            picture.size.width < stage.size.width && picture.size.height <= stage.size.height,
            "a 4:3 picture does not take the whole stage: {picture:?} in {stage:?}"
        );
        cx.update(|window, cx| {
            window.click_at(
                "media-viewer-picture",
                picture.center() - picture.origin,
                cx,
            )
        });
        draw(cx);
        assert!(logged(&log).is_empty(), "{:?}", logged(&log));
        assert!(present(cx, "media-viewer"));
        // The stage's corner is beside the picture.
        let beside = point(px(4.), px(4.));
        cx.update(|window, cx| window.click_at("media-viewer-stage", beside, cx));
        draw(cx);
        assert_eq!(logged(&log), ["close Scrim"]);
        assert!(!present(cx, "media-viewer"));
    }

    #[gpui_kit::test]
    fn focus_starts_on_close_and_goes_back_after_escape_and_after_close(cx: &mut TestAppContext) {
        let (_, cx, log) = start(cx, 900., five(), 0);
        assert!(focused(cx, "media-viewer-close"), "focus starts on Close");
        press(cx, "escape");
        assert_eq!(logged(&log), ["close Escape"]);
        assert!(focused(cx, "opener"), "back on what opened it");

        click(cx, "opener");
        assert!(focused(cx, "media-viewer-close"));
        click(cx, "media-viewer-close");
        assert_eq!(logged(&log), ["close Escape", "close Button"]);
        assert!(focused(cx, "opener"), "back on what opened it");
    }

    #[gpui_kit::test]
    fn download_asks_for_the_picture_showing(cx: &mut TestAppContext) {
        let (_, cx, log) = start(cx, 900., five(), 2);
        click(cx, "media-viewer-download");
        assert_eq!(logged(&log), ["download 2"]);
    }

    #[gpui_kit::test]
    fn a_picture_not_here_yet_shows_a_named_spinner(cx: &mut TestAppContext) {
        let items = vec![ready("a.png"), MediaViewerItem::new("slow.png")];
        let (_, cx, _) = start(cx, 900., items, 1);
        assert!(present(cx, "media-viewer-loading"));
        assert!(cx.update(|window, _| window.try_find_by_label("Loading slow.png").is_some()));
        assert!(!present(cx, "media-viewer-picture"));
        assert!(!present(cx, "media-viewer-failed"));
    }

    #[gpui_kit::test]
    fn bidi_controls_in_a_name_are_not_drawn(cx: &mut TestAppContext) {
        let items = vec![MediaViewerItem::new("photo\u{202E}gnp.exe")];
        let (_, cx, _) = start(cx, 900., items, 0);
        assert!(cx.update(|window, _| window.try_find_by_label("Loading photognp.exe").is_some()));
        assert!(cx.update(|window, _| window.try_find_by_label("Download photognp.exe").is_some()));
    }

    #[gpui_kit::test]
    fn bidi_controls_in_a_name_are_not_in_a_loaded_pictures_label_either(cx: &mut TestAppContext) {
        let items = vec![ready("photo\u{202E}gnp.exe")];
        let (_, cx, _) = start(cx, 900., items, 0);
        let label = cx.update(|window, _| {
            window
                .find("media-viewer-picture")
                .label()
                .map(str::to_owned)
        });
        assert_eq!(label.as_deref(), Some("photognp.exe"));
        assert!(
            cx.update(|window, _| window.try_find_by_label("photo\u{202E}gnp.exe").is_none()),
            "the raw name is nowhere in the tree"
        );
    }

    #[test]
    fn the_picture_is_an_image_in_the_accessibility_tree_under_its_name() {
        // The test snapshot lists elements without a role; the accessibility tree does not, so ask
        // the element what it would write there.
        let element = frame(
            picture(64, 48),
            "holiday.png".into(),
            || div().into_any_element(),
            None,
        )
        .into_element();
        assert_eq!(element.a11y_role(), Some(Role::Image));
        let mut node = gpui_kit::accesskit::Node::new(Role::Image);
        element.write_a11y_info(&mut node);
        assert_eq!(node.label(), Some("holiday.png"));
    }

    /// Where a press beside the picture can land: the middle of the empty band (stage-relative).
    fn empty_band(picture: Bounds<Pixels>, stage: Bounds<Pixels>) -> Point<Pixels> {
        let (sideways, above) = (picture.left() - stage.left(), picture.top() - stage.top());
        assert!(
            sideways > px(20.) || above > px(20.),
            "the picture is smaller than the stage on one axis: {picture:?} in {stage:?}"
        );
        if sideways > above {
            point(sideways / 2., stage.size.height / 2.)
        } else {
            point(stage.size.width / 2., above / 2.)
        }
    }

    #[gpui_kit::test]
    fn the_box_of_a_picture_larger_than_the_stage_is_the_fitted_size(cx: &mut TestAppContext) {
        // Landscape and portrait in a wide window, landscape in a narrow one.
        for (width, w, h) in [(900., 1600, 1200), (900., 1200, 1600), (390., 1600, 1200)] {
            let (_, cx, log) = start(cx, width, vec![sized("big.png", w, h)], 0);
            let (picture, stage) = cx.update(|window, _| {
                (
                    window.find("media-viewer-picture").bounds(),
                    window.find("media-viewer-stage").bounds(),
                )
            });
            let expected = fit(
                size(w as f32, h as f32),
                size(
                    f32::from(stage.size.width) - 2. * SPACE_SM,
                    f32::from(stage.size.height) - 2. * SPACE_SM,
                ),
            );
            assert!(
                (f32::from(picture.size.width) - expected.width).abs() < 1.
                    && (f32::from(picture.size.height) - expected.height).abs() < 1.,
                "{width}: the box is {picture:?}, the fitted size {expected:?}"
            );
            // A press on the picture stays, one in the empty band closes.
            cx.update(|window, cx| {
                window.click_at(
                    "media-viewer-picture",
                    picture.center() - picture.origin,
                    cx,
                )
            });
            draw(cx);
            assert!(logged(&log).is_empty(), "{width}: {:?}", logged(&log));
            let band = empty_band(picture, stage);
            cx.update(|window, cx| window.click_at("media-viewer-stage", band, cx));
            draw(cx);
            assert_eq!(logged(&log), ["close Scrim"], "{width}");
        }
    }

    #[gpui_kit::test]
    fn a_press_above_or_below_a_side_button_closes_and_one_on_it_steps(cx: &mut TestAppContext) {
        let items = vec![sized("a.png", 1600, 1200), ready("b.png")];
        let (_, cx, log) = start(cx, 900., items, 0);
        let (prev, stage) = cx.update(|window, _| {
            (
                window.find("media-viewer-prev").bounds(),
                window.find("media-viewer-stage").bounds(),
            )
        });
        let column = prev.center().x - stage.left();
        for press_y in [px(4.), stage.size.height - px(4.)] {
            cx.update(|window, cx| {
                window.click_at("media-viewer-stage", point(column, press_y), cx)
            });
            draw(cx);
            assert_eq!(logged(&log), ["close Scrim"], "a press at y {press_y:?}");
            log.borrow_mut().clear();
            click(cx, "opener");
            assert!(present(cx, "media-viewer"));
        }
        click(cx, "media-viewer-next");
        assert_eq!(logged(&log), ["index 1"]);
    }

    #[gpui_kit::test]
    fn a_failed_picture_says_so_and_stepping_still_works(cx: &mut TestAppContext) {
        let items = vec![
            ready("a.png"),
            MediaViewerItem::new("bad.png").failed(true),
            ready("c.png"),
        ];
        let (_, cx, log) = start(cx, 900., items, 0);
        assert!(!present(cx, "media-viewer-failed"));
        press(cx, "right");
        assert!(present(cx, "media-viewer-failed"));
        assert!(!present(cx, "media-viewer-picture"));
        assert!(!present(cx, "media-viewer-loading"));
        press(cx, "right");
        assert!(!present(cx, "media-viewer-failed"));
        assert!(present(cx, "media-viewer-picture"));
        press(cx, "left");
        press(cx, "left");
        assert_eq!(logged(&log), ["index 1", "index 2", "index 1", "index 0"]);
        assert!(present(cx, "media-viewer-picture"));
    }

    #[gpui_kit::test]
    fn a_long_name_takes_one_line_and_leaves_the_buttons_in_the_window(cx: &mut TestAppContext) {
        let name = "a-very-long-holiday-photograph-name-that-goes-on-and-on-and-on-for-a-while-IMG_20261219_184512_final_v2.png";
        let items = vec![ready(name), ready("b.png")];
        for width in [900., 390.] {
            let (_, cx, _) = start(cx, width, items.clone(), 0);
            cx.update(|window, _| {
                let title = window.find("media-viewer-title").bounds();
                let count = window.find("media-viewer-count").bounds();
                let close = window.find("media-viewer-close").bounds();
                assert!(title.size.height < px(40.), "one line: {title:?}");
                assert!(title.right() <= count.left(), "{title:?} {count:?}");
                assert!(close.right() <= px(width), "{close:?}");
                let next = window.find("media-viewer-next").bounds();
                assert!(
                    next.right() <= px(width) && next.left() >= px(0.),
                    "{next:?}"
                );
                let stage = window.find("media-viewer-stage").bounds();
                assert!(
                    stage.right() <= px(width),
                    "no horizontal overflow: {stage:?}"
                );
            });
        }
    }
}
