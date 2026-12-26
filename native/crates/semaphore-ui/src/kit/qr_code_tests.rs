//! QrCode: every module a whole number of device pixels, the quiet zone, the painted rectangles
//! against the modules of the code, the states, and nothing of the text in `Debug` or the
//! accessibility tree. No QR reader is among our dependencies, so reading back means rebuilding the
//! modules from what is painted.

use super::qr_code::{QUIET_ZONE, fit, runs};
use super::{QrCode, QrCodeSize};
use crate::dms::rig::{Rig, rig};
use core::prelude::v1::test;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::*;
use semaphore_core::qr::encode;

const LINK: &str =
    "https://chat.example.com/#/link?v=1&s=Zk3qP9sVbN1xT7mR4cW8yH2jL6dF0aGeUiOoKtBnQwE";

/// The sizes at the pixel ratios people have.
fn squares() -> impl Iterator<Item = u32> {
    [QrCodeSize::Sm, QrCodeSize::Md]
        .into_iter()
        .flat_map(|size| {
            [1.0_f32, 1.25, 1.5, 1.75, 2.0, 3.0]
                .into_iter()
                .map(move |scale| (size.px() * scale).round() as u32)
        })
}

#[test]
fn modules_are_whole_pixels_and_the_quiet_zone_stays_clear() {
    let pattern = encode(LINK).expect("a code");
    for square in squares() {
        let fit = fit(square, pattern.side()).expect("it fits");
        let code = fit.module * pattern.side() as u32;
        let quiet = QUIET_ZONE as u32 * fit.module;
        assert!(fit.offset >= quiet, "{square}: {fit:?}");
        assert!(square - fit.offset - code >= quiet, "{square}: {fit:?}");
        // As large as it can be: one pixel more a module would eat the quiet zone.
        assert!((fit.module + 1) * (pattern.side() + 2 * QUIET_ZONE) as u32 > square);
    }
}

#[test]
fn what_is_painted_is_the_code() {
    let pattern = encode(LINK).expect("a code");
    for square in squares() {
        let fit = fit(square, pattern.side()).expect("it fits");
        let mut painted = vec![false; (square * square) as usize];
        for (x, y, width, height) in runs(&pattern, fit) {
            for row in y..y + height {
                for column in x..x + width {
                    painted[(row * square + column) as usize] = true;
                }
            }
        }
        for row in 0..square {
            for column in 0..square {
                let module = |pixel: u32| {
                    pixel
                        .checked_sub(fit.offset)
                        .map(|pixel| (pixel / fit.module) as usize)
                };
                let dark = module(column)
                    .zip(module(row))
                    .is_some_and(|(x, y)| pattern.dark(x, y));
                assert_eq!(
                    painted[(row * square + column) as usize],
                    dark,
                    "{square} at {column},{row}"
                );
            }
        }
    }
}

#[test]
fn a_square_too_small_for_a_pixel_a_module_has_no_fit() {
    assert_eq!(fit(184, 177), None);
    assert!(fit(185, 177).is_some());
}

#[test]
fn debug_leaves_the_text_out() {
    let code = QrCode::new("code", "Code for your phone").content(LINK);
    let printed = format!("{code:?}");
    assert!(printed.contains("Code for your phone"), "{printed}");
    assert!(!printed.contains("example.com"), "{printed}");
    assert!(!printed.contains("Zk3q"), "{printed}");
}

struct Show(Option<&'static str>);

impl EventEmitter<()> for Show {}

impl Render for Show {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let code = QrCode::new("code", "Code for your phone");
        div().size_full().child(match self.0 {
            Some(text) => code.content(text),
            None => code,
        })
    }
}

/// The names of the elements of `role`, and the code's drawn side.
fn shown(text: Option<&'static str>, role: Role, cx: &mut TestAppContext) -> (Vec<String>, f32) {
    let rig: Rig<Show, ()> = rig(cx, 800., move |_, _| Show(text));
    rig.with(cx, |_, window, _| {
        let names = window
            .find_all_by_role(role)
            .iter()
            .map(|node| node.label().unwrap_or_default().to_owned())
            .collect();
        let side = window.find("code").bounds().size.width.as_f32();
        (names, side)
    })
}

#[gpui_kit::test]
fn a_drawn_code_is_an_image_named_by_its_label(cx: &mut TestAppContext) {
    let (names, side) = shown(Some(LINK), Role::Image, cx);
    assert_eq!(names, ["Code for your phone"]);
    assert_eq!(side, QrCodeSize::Md.px());
}

#[gpui_kit::test]
fn the_wait_holds_the_same_space(cx: &mut TestAppContext) {
    let (images, side) = shown(None, Role::Image, cx);
    assert!(images.is_empty(), "{images:?}");
    assert_eq!(side, QrCodeSize::Md.px());
}

#[gpui_kit::test]
fn an_empty_text_says_so(cx: &mut TestAppContext) {
    let (names, side) = shown(Some(""), Role::Status, cx);
    assert_eq!(names, ["Can\u{2019}t show the code."]);
    assert_eq!(side, QrCodeSize::Md.px());
}

#[gpui_kit::test]
fn a_too_long_text_says_so_without_quoting_it(cx: &mut TestAppContext) {
    let long: &'static str = "secret-".repeat(1000).leak();
    let (names, _) = shown(Some(long), Role::Status, cx);
    assert_eq!(names, ["Can\u{2019}t show the code."]);
}
