//! The floating call card: its geometry and words (pure), and what it draws, asks for and does
//! under the pointer and the keys; and the call surface beside it.

use super::super::{SurfaceTile, shows_surface_beside_card};
use super::*;
use crate::dms::rig::{Rig, rig};
use crate::voice::TileDemand;
use core::prelude::v1::test;
use gpui_kit::test::TestWindowExt as _;
use std::cell::RefCell;
use std::rc::Rc;

const AREA: (f32, f32) = (1200., 800.);

// ---------------------------------------------------------------------------------------------
// Geometry and words

#[test]
fn the_card_sits_in_its_corner_clear_of_the_composer() {
    let width = 320.;
    let height = card_height(width);
    assert_eq!(height, (320. - 10.) * 9. / 16. + 28. + 10.);
    assert_eq!(
        card_origin(CardCorner::TopLeft, width, AREA),
        (16., 16.),
        "the margin from the edges"
    );
    let (x, y) = card_origin(CardCorner::BottomRight, width, AREA);
    assert_eq!(x, 1200. - 16. - 320.);
    assert!(
        y + height <= 800. - 64.,
        "the bottom corners clear the composer's row"
    );
}

#[test]
fn a_card_snaps_to_the_quarter_its_centre_is_in() {
    assert_eq!(nearest_corner((100., 100.), AREA), CardCorner::TopLeft);
    assert_eq!(nearest_corner((900., 100.), AREA), CardCorner::TopRight);
    assert_eq!(nearest_corner((100., 700.), AREA), CardCorner::BottomLeft);
    assert_eq!(nearest_corner((601., 401.), AREA), CardCorner::BottomRight);
}

#[test]
fn the_width_keeps_to_its_bounds_and_the_window() {
    assert_eq!(fit_width(100., AREA), Some(CARD_MIN_WIDTH));
    assert_eq!(fit_width(900., AREA), Some(CARD_MAX_WIDTH));
    assert_eq!(fit_width(400., AREA), Some(400.));
    // A short window: the card's height bounds its width.
    let short = max_width((1200., 380.)).expect("fits");
    assert!((CARD_MIN_WIDTH..CARD_MAX_WIDTH).contains(&short));
    let (_, y) = card_origin(CardCorner::TopLeft, short, (1200., 380.));
    assert!(y + card_height(short) <= 380.);
    assert_eq!(
        max_width((250., 800.)),
        None,
        "too narrow for the narrowest card"
    );
    assert_eq!(max_width((1200., 250.)), None, "too short");
}

#[test]
fn the_handle_grows_the_card_into_the_window() {
    assert_eq!(resized(320., CardCorner::BottomRight, -40.), 360.);
    assert_eq!(resized(320., CardCorner::TopLeft, 40.), 360.);
    assert_eq!(resized(320., CardCorner::TopRight, 40.), 280.);
}

#[test]
fn arrows_go_to_the_corner_that_way() {
    use CardCorner::*;
    assert_eq!(BottomRight.toward(Toward::Left), BottomLeft);
    assert_eq!(BottomRight.toward(Toward::Up), TopRight);
    assert_eq!(BottomRight.toward(Toward::Right), BottomRight);
    assert_eq!(TopLeft.toward(Toward::Down), BottomLeft);
    for corner in CardCorner::ALL {
        assert_eq!(CardCorner::from_key(corner.key()), Some(corner));
    }
    assert_eq!(CardCorner::from_key("middle"), None);
}

fn stream(kind: TileKind, audio_muted: Option<bool>) -> CardStream {
    CardStream {
        sid: "s1".into(),
        name: "dropbear".into(),
        kind,
        speaking: false,
        audio_muted,
    }
}

fn model(kind: TileKind, audio_muted: Option<bool>, always: bool) -> CallCardModel {
    CallCardModel {
        stream: stream(kind, audio_muted),
        room: "Squad Up".into(),
        count: 4,
        reconnecting: false,
        always_show_controls: always,
    }
}

#[test]
fn the_card_names_the_stream_and_the_call() {
    assert_eq!(
        card_label(&stream(TileKind::Screen, None)),
        "dropbear \u{b7} Screen"
    );
    assert_eq!(
        card_label(&stream(TileKind::Camera, None)),
        "dropbear \u{b7} Camera"
    );
    let mut call = model(TileKind::Screen, None, false);
    assert_eq!(card_footer(&call), "Squad Up \u{b7} 4 in call");
    call.reconnecting = true;
    assert_eq!(card_footer(&call), "Reconnecting\u{2026}");
}

#[test]
fn the_surface_beside_the_card_keeps_only_what_is_left() {
    let tile = |id: &str, watched| SurfaceTile {
        id: id.into(),
        name: id.into(),
        kind: TileKind::Screen,
        watched,
        speaking: false,
    };
    assert!(!shows_surface_beside_card(&[tile("a", true)], false));
    assert!(shows_surface_beside_card(&[tile("a", true)], true));
    assert!(shows_surface_beside_card(
        &[tile("a", true), tile("b", false)],
        false
    ));
    assert!(shows_surface_beside_card(
        &[tile("a", true), tile("b", true)],
        false
    ));
}

// ---------------------------------------------------------------------------------------------
// The card in a window

type Log = Rc<RefCell<Vec<TileDemand>>>;

struct CardHost {
    card: Entity<CallCard>,
}

impl EventEmitter<CallCardEvent> for CardHost {}

impl Render for CardHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().relative().child(self.card.clone())
    }
}

fn card_rig(
    cx: &mut TestAppContext,
    model: CallCardModel,
    place: CardPlace,
) -> (Rig<CardHost, CallCardEvent>, Log) {
    let log: Log = Rc::default();
    let shared = log.clone();
    let rig = rig(cx, AREA.0, move |_, cx| {
        let demands = Rc::new(move |list: Vec<TileDemand>| *shared.borrow_mut() = list);
        let card = cx.new(|cx| CallCard::new(model, place, None, demands, cx));
        cx.subscribe(&card, |_, _, event: &CallCardEvent, cx| {
            cx.emit(event.clone())
        })
        .detach();
        CardHost { card }
    });
    // The first frame measures the area; the second draws the card.
    rig.with(cx, |_, _, _| ());
    (rig, log)
}

fn bounds(rig: &Rig<CardHost, CallCardEvent>, cx: &mut TestAppContext, id: &str) -> Bounds<Pixels> {
    let id = id.to_owned();
    rig.with(cx, move |_, window, _| window.find(id).bounds())
}

#[gpui_kit::test]
fn the_card_asks_for_its_stream_at_its_size(cx: &mut TestAppContext) {
    let (rig, log) = card_rig(
        cx,
        model(TileKind::Screen, None, false),
        CardPlace::default(),
    );
    let card = bounds(&rig, cx, "call-card");
    assert_eq!(f32::from(card.size.width), CARD_DEFAULT_WIDTH);
    let (x, y) = card_origin(CardCorner::BottomRight, CARD_DEFAULT_WIDTH, AREA);
    assert_eq!((f32::from(card.origin.x), f32::from(card.origin.y)), (x, y));
    let asked = log.borrow().clone();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].track_sid, "s1");
    assert!(!asked[0].focused, "never the focused share's top layer");
    let tile = bounds(&rig, cx, "call-card-tile");
    let scale = rig.with(cx, |_, window, _| window.scale_factor());
    assert_eq!(
        asked[0].width_px,
        (f32::from(tile.size.width) * scale) as u32,
        "the card's picture, in physical pixels"
    );
    assert_eq!(
        f32::from(tile.size.width),
        CARD_DEFAULT_WIDTH - 2. * CARD_INSET
    );
    let card = bounds(&rig, cx, "call-card");
    assert!((f32::from(card.size.height) - card_height(CARD_DEFAULT_WIDTH)).abs() <= 0.5);
}

#[gpui_kit::test]
fn the_buttons_show_on_hover_and_do_what_they_say(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Screen, Some(false), false),
        CardPlace::default(),
    );
    assert!(!rig.has(cx, "call-card-open"), "hidden until hovered");
    rig.with(cx, |_, window, cx| window.hover("call-card", cx));
    assert!(rig.has(cx, "call-card-open"));
    rig.click(cx, "call-card-mute");
    rig.click(cx, "call-card-open");
    rig.click(cx, "call-card-stop");
    assert_eq!(
        rig.events(),
        [
            CallCardEvent::ToggleMute,
            CallCardEvent::Open,
            CallCardEvent::StopWatching
        ]
    );
}

#[gpui_kit::test]
fn only_a_share_with_audio_can_be_muted(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Camera, None, true),
        CardPlace::default(),
    );
    assert!(rig.has(cx, "call-card-stop"));
    assert!(!rig.has(cx, "call-card-mute"));
}

#[gpui_kit::test]
fn a_double_click_opens_the_call_view(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Screen, None, false),
        CardPlace::default(),
    );
    rig.with(cx, |_, window, cx| {
        window.double_click("call-card-tile", cx)
    });
    assert_eq!(rig.events(), [CallCardEvent::Open]);
}

#[gpui_kit::test]
fn a_drag_snaps_to_the_nearest_corner(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Screen, None, false),
        CardPlace::default(),
    );
    let card = bounds(&rig, cx, "call-card");
    let from = card.center();
    let to = point(px(300.), px(200.));
    rig.with(cx, move |_, window, cx| window.drag(from, to, cx));
    assert_eq!(
        rig.events(),
        [CallCardEvent::Placed(CardPlace {
            corner: CardCorner::TopLeft,
            width: CARD_DEFAULT_WIDTH,
        })]
    );
    let card = bounds(&rig, cx, "call-card");
    assert_eq!(
        (f32::from(card.origin.x), f32::from(card.origin.y)),
        (CARD_MARGIN, CARD_MARGIN)
    );
    // A short move is no drag: it stays.
    rig.clear();
    let from = card.center();
    rig.with(cx, move |_, window, cx| {
        window.drag(from, point(from.x + px(2.), from.y), cx)
    });
    assert_eq!(rig.events(), []);
}

#[gpui_kit::test]
fn the_handle_resizes_within_bounds(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Screen, None, false),
        CardPlace::default(),
    );
    let handle = bounds(&rig, cx, "call-card-resize").center();
    rig.with(cx, move |_, window, cx| {
        window.drag(handle, point(handle.x - px(80.), handle.y - px(45.)), cx)
    });
    assert_eq!(
        rig.events(),
        [CallCardEvent::Placed(CardPlace {
            corner: CardCorner::BottomRight,
            width: CARD_DEFAULT_WIDTH + 80.,
        })]
    );
    rig.clear();
    let handle = bounds(&rig, cx, "call-card-resize").center();
    rig.with(cx, move |_, window, cx| {
        window.drag(handle, point(handle.x - px(900.), handle.y), cx)
    });
    assert_eq!(
        rig.events(),
        [CallCardEvent::Placed(CardPlace {
            corner: CardCorner::BottomRight,
            width: CARD_MAX_WIDTH,
        })]
    );
}

#[gpui_kit::test]
fn keys_move_resize_and_open_it(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Screen, None, false),
        CardPlace::default(),
    );
    rig.with(cx, |host, window, cx| {
        let focus = host.read(cx).card.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    for key in ["left", "up", "=", "-", "-", "enter"] {
        rig.with(cx, move |_, window, cx| window.press(key, cx));
    }
    let placed = |corner, width| CallCardEvent::Placed(CardPlace { corner, width });
    assert_eq!(
        rig.events(),
        [
            placed(CardCorner::BottomLeft, CARD_DEFAULT_WIDTH),
            placed(CardCorner::TopLeft, CARD_DEFAULT_WIDTH),
            placed(CardCorner::TopLeft, CARD_DEFAULT_WIDTH + CARD_STEP),
            placed(CardCorner::TopLeft, CARD_DEFAULT_WIDTH),
            placed(CardCorner::TopLeft, CARD_DEFAULT_WIDTH - CARD_STEP),
            CallCardEvent::Open,
        ]
    );
}

#[gpui_kit::test]
fn a_saved_place_is_where_it_draws(cx: &mut TestAppContext) {
    let place = CardPlace {
        corner: CardCorner::TopRight,
        width: 1000.,
    };
    let (rig, _) = card_rig(cx, model(TileKind::Camera, None, false), place);
    let card = bounds(&rig, cx, "call-card");
    assert_eq!(f32::from(card.size.width), CARD_MAX_WIDTH, "bounded");
    assert_eq!(
        f32::from(card.origin.x),
        AREA.0 - CARD_MARGIN - CARD_MAX_WIDTH
    );
}

/// A button's press is no drag, and a drag that a button's click ends still ends: after Open, the
/// next press on Stop watching works (it didn't once: the click stopped the drag's release).
#[gpui_kit::test]
fn the_buttons_keep_working_after_a_move(cx: &mut TestAppContext) {
    let (rig, _) = card_rig(
        cx,
        model(TileKind::Camera, None, false),
        CardPlace::default(),
    );
    let from = bounds(&rig, cx, "call-card").center();
    rig.with(cx, move |_, window, cx| {
        window.drag(from, point(px(300.), px(200.)), cx)
    });
    rig.with(cx, |_, window, cx| window.hover("call-card", cx));
    rig.click(cx, "call-card-open");
    rig.with(cx, |_, window, cx| window.hover("call-card", cx));
    rig.click(cx, "call-card-stop");
    assert_eq!(
        rig.events(),
        [
            CallCardEvent::Placed(CardPlace {
                corner: CardCorner::TopLeft,
                width: CARD_DEFAULT_WIDTH,
            }),
            CallCardEvent::Open,
            CallCardEvent::StopWatching,
        ]
    );
}
