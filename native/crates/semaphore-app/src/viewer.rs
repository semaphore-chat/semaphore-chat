//! The picture viewer: a message's pictures in the kit's `MediaViewer`, one at a time. The set is
//! a snapshot from when it opened; the picture shown is whatever `index` points at, so an answer
//! that arrives late for another picture never changes what is on screen.

use crate::files::AppMedia;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::AttachmentView;
use semaphore_ui::kit::{MediaViewer, MediaViewerItem};
use semaphore_ui::messages::{LruImageCache, MediaRef};
use std::rc::Rc;

/// What the viewer asks of the app.
#[derive(Debug, Clone, PartialEq)]
pub enum ViewerEvent {
    /// Escape, Close or a press beside the picture.
    Close,
    /// Download, for the picture shown.
    Download(AttachmentView),
}

pub struct PictureViewer {
    pictures: Vec<AttachmentView>,
    index: usize,
    media: Rc<AppMedia>,
    /// The bounded decode cache the list's full-size pictures go through.
    cache: Entity<LruImageCache>,
}

impl EventEmitter<ViewerEvent> for PictureViewer {}

impl PictureViewer {
    pub fn new(
        pictures: Vec<AttachmentView>,
        index: usize,
        media: Rc<AppMedia>,
        cache: Entity<LruImageCache>,
    ) -> Self {
        let index = index.min(pictures.len().saturating_sub(1));
        Self {
            pictures,
            index,
            media,
            cache,
        }
    }

    /// The picture on show.
    pub fn shown(&self) -> Option<&AttachmentView> {
        self.pictures.get(self.index)
    }

    /// The shown picture as the kit draws it: the full file when decoded, a spinner while it is
    /// on its way, the failed face when it can't be shown.
    fn item(&self, picture: &AttachmentView, window: &mut Window, cx: &mut App) -> MediaViewerItem {
        let item = MediaViewerItem::new(picture.filename.clone());
        let render = match self.media.full_image(picture) {
            MediaRef::Ready(image) => Some(Ok(image)),
            MediaRef::Resource(resource) => self
                .cache
                .update(cx, |cache, cx| cache.load(&resource, window, cx)),
            MediaRef::Pending => None,
            MediaRef::Missing => return item.failed(true),
        };
        match render {
            Some(Ok(image)) => item.src(ImageSource::Render(image)),
            Some(Err(_)) => item.failed(true),
            None => item,
        }
    }
}

impl Render for PictureViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let items: Vec<MediaViewerItem> = self
            .pictures
            .iter()
            .enumerate()
            .map(|(at, picture)| {
                if at == self.index {
                    self.item(picture, window, cx)
                } else {
                    MediaViewerItem::new(picture.filename.clone())
                }
            })
            .collect();
        let this = cx.entity();
        MediaViewer::new("image-viewer", items, self.index)
            .on_index_change({
                let this = this.clone();
                move |next, _, cx| {
                    this.update(cx, |viewer, cx| {
                        viewer.index = next.min(viewer.pictures.len().saturating_sub(1));
                        cx.notify();
                    })
                }
            })
            .on_close({
                let this = this.clone();
                move |_, _, cx| this.update(cx, |_, cx| cx.emit(ViewerEvent::Close))
            })
            .on_download(move |at, _, cx| {
                this.update(cx, |viewer, cx| {
                    if let Some(picture) = viewer.pictures.get(at) {
                        cx.emit(ViewerEvent::Download(picture.clone()));
                    }
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::{FileStore, PreviewFetcher, file_path};
    use crate::runtime::{Activity, Exec};
    use core::prelude::v1::test;
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use semaphore_core::model::AttachmentKind;
    use semaphore_core::platform::{Clock, EventSink};
    use semaphore_core::{Core, CoreEvent};
    use semaphore_ui::kit::{BehaviourRoot, Button};
    use std::cell::RefCell;
    use std::sync::Arc;

    struct FixedClock;
    impl Clock for FixedClock {
        fn now_ms(&self) -> u64 {
            0
        }
    }
    struct NoEvents;
    impl EventSink for NoEvents {
        fn on_event(&self, _: CoreEvent) {}
    }

    fn picture(name: &str) -> AttachmentView {
        AttachmentView {
            file_id: format!("file-{name}"),
            filename: name.to_owned(),
            mime_type: "image/png".into(),
            size_bytes: 0,
            kind: AttachmentKind::Image,
            has_thumbnail: false,
            width: None,
            height: None,
        }
    }

    /// A 1x1 PNG.
    fn png() -> Vec<u8> {
        let mut bytes = Vec::new();
        image::DynamicImage::new_rgba8(1, 1)
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .expect("encode");
        bytes
    }

    /// The message list's stand-in (a focusable button that opens the viewer, as a pressed
    /// picture does) and the root's place for the open viewer. `escapes` counts Escape presses
    /// that got past the viewer to the window's root.
    struct Host {
        viewer: Option<Entity<PictureViewer>>,
        pictures: Vec<AttachmentView>,
        index: usize,
        media: Rc<AppMedia>,
        cache: Entity<LruImageCache>,
        events: Rc<RefCell<Vec<ViewerEvent>>>,
        escapes: Rc<RefCell<u32>>,
        _subscription: Option<Subscription>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let this = cx.entity();
            let escapes = self.escapes.clone();
            let page = div()
                .size_full()
                .child(
                    Button::new("list-picture", "Open").on_click(move |_, window, cx| {
                        this.update(cx, |host, cx| {
                            let viewer = cx.new(|_| {
                                PictureViewer::new(
                                    host.pictures.clone(),
                                    host.index,
                                    host.media.clone(),
                                    host.cache.clone(),
                                )
                            });
                            host._subscription =
                                Some(cx.subscribe_in(&viewer, window, |host, _, event, _, cx| {
                                    host.events.borrow_mut().push(event.clone());
                                    if *event == ViewerEvent::Close {
                                        host.viewer = None;
                                        host._subscription = None;
                                    }
                                    cx.notify();
                                }));
                            host.viewer = Some(viewer);
                            cx.notify();
                        })
                    }),
                );
            BehaviourRoot::new(
                div()
                    .size_full()
                    .on_key_down(move |event, _, _| {
                        if event.keystroke.key == "escape" {
                            *escapes.borrow_mut() += 1;
                        }
                    })
                    .child(page)
                    .children(self.viewer.clone()),
            )
        }
    }

    struct Rig {
        host: Entity<Host>,
        store: Arc<FileStore>,
        events: Rc<RefCell<Vec<ViewerEvent>>>,
        escapes: Rc<RefCell<u32>>,
        _runtime: tokio::runtime::Runtime,
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }

    fn start(
        cx: &mut TestAppContext,
        pictures: Vec<AttachmentView>,
        index: usize,
    ) -> (Rig, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            semaphore_ui::theme::init(cx);
            semaphore_ui::kit::set_reduced_motion(true, cx);
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let core = Arc::new(Core::new(Arc::new(FixedClock), Arc::new(NoEvents)));
        let exec = Exec::new(runtime.handle().clone(), Arc::new(Activity::default()));
        let (arrived, _) = async_channel::unbounded();
        let store = Arc::new(FileStore::default());
        let media = Rc::new(AppMedia {
            core,
            exec,
            store: store.clone(),
            previews: Arc::new(PreviewFetcher::new(false)),
            arrived,
            community: RefCell::new(None),
        });
        let cache = cx.update(|cx| LruImageCache::new(1 << 24, cx));
        let events: Rc<RefCell<Vec<ViewerEvent>>> = Rc::default();
        let escapes: Rc<RefCell<u32>> = Rc::default();
        let (host, cx) = cx.add_window_view({
            let (events, escapes) = (events.clone(), escapes.clone());
            move |_, _| Host {
                viewer: None,
                pictures,
                index,
                media,
                cache,
                events,
                escapes,
                _subscription: None,
            }
        });
        cx.update(|window, _| window.resize(size(px(900.), px(600.))));
        draw(cx);
        cx.update(|window, _| window.activate_window());
        cx.update(|window, cx| window.click("list-picture", cx));
        draw(cx);
        draw(cx);
        let rig = Rig {
            host,
            store,
            events,
            escapes,
            _runtime: runtime,
        };
        (rig, cx)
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

    fn shown_name(cx: &mut VisualTestContext) -> Option<String> {
        cx.update(|window, _| {
            window
                .try_find("media-viewer")
                .and_then(|node| node.label().map(str::to_owned))
        })
    }

    fn open(rig: &Rig, cx: &mut VisualTestContext) -> bool {
        rig.host.read_with(cx, |host, _| host.viewer.is_some())
    }

    fn focused(cx: &mut VisualTestContext, id: &'static str) -> bool {
        cx.update(|window, _| {
            window
                .try_find(id)
                .is_some_and(|node| node.focused() == Some(true))
        })
    }

    #[gpui_kit::test]
    fn it_opens_on_the_pressed_picture_and_stepping_shows_the_next(cx: &mut TestAppContext) {
        let (rig, cx) = start(cx, vec![picture("a.png"), picture("b.png")], 1);
        assert_eq!(shown_name(cx).as_deref(), Some("b.png"));
        assert!(
            cx.update(|window, _| window.try_find_by_label("Loading b.png").is_some()),
            "the pressed picture is on its way"
        );
        press(cx, "left");
        assert_eq!(shown_name(cx).as_deref(), Some("a.png"));
        press(cx, "left");
        assert_eq!(shown_name(cx).as_deref(), Some("a.png"), "no wrap");
        assert!(open(&rig, cx));
    }

    #[gpui_kit::test]
    fn a_late_answer_for_an_earlier_picture_does_not_replace_the_one_shown(
        cx: &mut TestAppContext,
    ) {
        let (rig, cx) = start(cx, vec![picture("a.png"), picture("b.png")], 0);
        assert!(
            cx.update(|window, _| window.try_find_by_label("Loading a.png").is_some()),
            "a.png was asked for and has not come"
        );
        press(cx, "right");
        assert_eq!(shown_name(cx).as_deref(), Some("b.png"));
        // a.png's file lands after the step.
        let stored = rig.store.finish(&file_path("file-a.png", false), Ok(png()));
        assert_eq!(stored, crate::files::Stored::Kept);
        draw(cx);
        draw(cx);
        assert_eq!(shown_name(cx).as_deref(), Some("b.png"));
        assert!(
            cx.update(|window, _| window.try_find_by_label("Loading b.png").is_some()),
            "still waiting for b.png, not showing a.png"
        );
    }

    #[gpui_kit::test]
    fn download_saves_the_picture_shown_not_the_one_it_opened_on(cx: &mut TestAppContext) {
        let (rig, cx) = start(
            cx,
            vec![picture("a.png"), picture("b.png"), picture("c.png")],
            0,
        );
        press(cx, "right");
        press(cx, "right");
        click(cx, "media-viewer-download");
        assert_eq!(
            *rig.events.borrow(),
            [ViewerEvent::Download(picture("c.png"))]
        );
    }

    #[gpui_kit::test]
    fn escape_closes_the_viewer_and_nothing_under_it(cx: &mut TestAppContext) {
        let (rig, cx) = start(cx, vec![picture("a.png"), picture("b.png")], 0);
        press(cx, "escape");
        assert!(!open(&rig, cx));
        assert_eq!(*rig.events.borrow(), [ViewerEvent::Close]);
        assert_eq!(*rig.escapes.borrow(), 0, "the key stopped at the viewer");
    }

    #[gpui_kit::test]
    fn focus_goes_back_to_the_list_when_it_closes(cx: &mut TestAppContext) {
        let (rig, cx) = start(cx, vec![picture("a.png"), picture("b.png")], 0);
        assert!(focused(cx, "media-viewer-close"), "starts on Close");
        press(cx, "escape");
        assert!(!open(&rig, cx));
        assert!(focused(cx, "list-picture"));

        click(cx, "list-picture");
        assert!(open(&rig, cx));
        click(cx, "media-viewer-close");
        assert!(!open(&rig, cx));
        assert!(focused(cx, "list-picture"));
    }

    #[gpui_kit::test]
    fn the_viewer_names_are_without_bidi_controls(cx: &mut TestAppContext) {
        let (_, cx) = start(cx, vec![picture("a\u{202E}gnp.exe")], 0);
        assert_eq!(shown_name(cx).as_deref(), Some("agnp.exe"));
    }
}
