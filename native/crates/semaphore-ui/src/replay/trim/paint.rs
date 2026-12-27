//! The timeline's drawing: the film and loudness (when the caller has them, a plain strip and
//! flat bars when not), the two ends, the playhead and the ruler's ticks; and the bar over it.

use crate::theme::Sem;
use gpui_kit::*;
use semaphore_core::trimmer::map::view_box;
use semaphore_core::trimmer::view::{END_WIDTH, Window as Span};
use semaphore_core::trimmer::{Clip, End};
use std::sync::Arc;

/// How much wider the timeline is than what it draws, at each side, so an end at the very edge
/// keeps its whole pressed width.
pub(super) const BLEED: f32 = 16.;
/// The film and loudness band: its top and height.
pub(super) const TOP: f32 = 10.;
pub(super) const BAND: f32 = 64.;
const FILM: f32 = 44.;
/// The whole element, with the ruler's labels under the band.
pub(super) const HEIGHT: f32 = 94.;
pub(super) const RULE_TOP: f32 = TOP + BAND + 6.;
/// The least room between two ruler labels.
const LABEL_GAP: f64 = 46.;
const STEPS: [f64; 10] = [1., 2., 5., 10., 15., 30., 60., 120., 300., 600.];

/// One frame of the film strip.
#[derive(Clone)]
pub struct FilmStill {
    /// Where in the replay it is from.
    pub at_ms: u64,
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` bytes.
    pub bgra: Arc<[u8]>,
}

/// What the timeline draws of the replay besides its length.
#[derive(Clone, Default)]
pub struct ReplayOverview {
    /// In the order of time.
    pub stills: Vec<FilmStill>,
    /// How loud the replay is, in equal parts of its length, 0..=1.
    pub loudness: Vec<f32>,
}

/// The overview, its stills made into images once.
#[derive(Default)]
pub(super) struct Drawn {
    stills: Vec<DrawnStill>,
    loudness: Vec<f32>,
}

struct DrawnStill {
    at: f64,
    width: f32,
    height: f32,
    /// What the image was made of: a later overview with the same bytes keeps the image.
    bytes: Arc<[u8]>,
    image: Arc<RenderImage>,
}

impl Drawn {
    /// `before` is what was drawn until now: a still it already had keeps its image.
    pub(super) fn new(overview: ReplayOverview, before: &Drawn) -> Self {
        let stills = overview
            .stills
            .into_iter()
            .filter_map(|still| {
                let (width, height) = (still.width as f32, still.height as f32);
                let had = before.stills.iter().find(|had| {
                    Arc::ptr_eq(&had.bytes, &still.bgra)
                        && (had.width, had.height) == (width, height)
                });
                let image = match had {
                    Some(had) => had.image.clone(),
                    None => {
                        let pixels = image::RgbaImage::from_raw(
                            still.width,
                            still.height,
                            still.bgra.to_vec(),
                        )?;
                        Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
                    }
                };
                Some(DrawnStill {
                    at: still.at_ms as f64 / 1000.,
                    width,
                    height,
                    bytes: still.bgra,
                    image,
                })
            })
            .collect();
        Self {
            stills,
            loudness: overview.loudness,
        }
    }

    /// The images `after` no longer draws: the window's copies of them are to be released.
    pub(super) fn gone(&self, after: &Drawn) -> Vec<Arc<RenderImage>> {
        self.stills
            .iter()
            .filter(|still| {
                !after
                    .stills
                    .iter()
                    .any(|kept| Arc::ptr_eq(&kept.image, &still.image))
            })
            .map(|still| still.image.clone())
            .collect()
    }

    pub(super) fn counts(&self) -> (usize, usize) {
        (self.stills.len(), self.loudness.len())
    }

    /// The loudest of the replay's `from..to`.
    fn level(&self, from: f64, to: f64, max: f64) -> f32 {
        let count = self.loudness.len();
        if count == 0 {
            return 0.;
        }
        let first = ((from / max * count as f64) as usize).min(count - 1);
        let last = ((to / max * count as f64).ceil() as usize).clamp(first + 1, count);
        self.loudness[first..last]
            .iter()
            .copied()
            .fold(0., f32::max)
    }
}

/// The ruler's labelled moments and their x.
pub(super) fn marks(window: &Span, max: f64, px: f64) -> Vec<(f64, f64)> {
    let step = STEPS
        .into_iter()
        .find(|step| step / window.width * px >= LABEL_GAP)
        .unwrap_or(600.);
    let mut at = (window.from / step).ceil().max(0.) * step;
    let mut marks = Vec::new();
    while at <= max && at <= window.to() {
        marks.push((at, window.x_of(at, px)));
        at += step;
    }
    marks
}

/// Pieces of time, halved until each is narrow enough, so every piece stays on its moment.
fn pieces(
    window: &Span,
    max: f64,
    px: f64,
    (wide, least): (f64, f64),
    draw: &mut dyn FnMut(f64, f64, f32, f32),
) {
    fn halve(
        (window, max, px, wide, least): (&Span, f64, f64, f64, f64),
        at: f64,
        step: f64,
        draw: &mut dyn FnMut(f64, f64, f32, f32),
    ) {
        if at >= max {
            return;
        }
        let (x0, x1) = (window.x_of(at, px), window.x_of(at + step, px));
        if x1 < 0. || x0 > px {
            return;
        }
        if x1 - x0 > wide && step > least {
            halve((window, max, px, wide, least), at, step / 2., draw);
            halve(
                (window, max, px, wide, least),
                at + step / 2.,
                step / 2.,
                draw,
            );
        } else {
            draw(at, step, x0 as f32, x1 as f32);
        }
    }
    let mut at = 0.;
    while at < max {
        halve((window, max, px, wide, least), at, 1024., draw);
        at += 1024.;
    }
}

pub(super) struct Scene {
    pub(super) clip: Clip,
    pub(super) window: Span,
    pub(super) drawn: Arc<Drawn>,
    /// The end held now.
    pub(super) held: Option<End>,
    /// The end the keyboard is on.
    pub(super) focused: Option<End>,
}

fn rect(origin: Point<Pixels>, x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(
        origin + point(px(x), px(y)),
        size(px(width.max(0.)), px(height)),
    )
}

/// Draws the timeline in `bounds`, which is [`BLEED`] wider than the strip at each side.
pub(super) fn timeline(
    scene: &Scene,
    sem: &Sem,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    _cx: &mut App,
) {
    let width = f32::from(bounds.size.width) - 2. * BLEED;
    if width <= 0. {
        return;
    }
    let origin = bounds.origin + point(px(BLEED), px(0.));
    let (clip, span) = (&scene.clip, &scene.window);
    let x = |at: f64| span.x_of(at, f64::from(width)) as f32;
    let (start, end) = (x(clip.start), x(clip.end));
    let band = rect(origin, 0., TOP, width, BAND);
    window.with_content_mask(Some(ContentMask { bounds: band }), |window| {
        window.paint_quad(fill(band, sem.role.fill).corner_radii(px(10.)));
        let (from, to) = (x(0.).max(0.), x(clip.max).min(width));
        let kept = rect(origin, from, TOP, to - from, BAND);
        window.with_content_mask(Some(ContentMask { bounds: kept }), |window| {
            film(scene, sem, origin, width, window);
            loudness(scene, sem, origin, width, window);
            // Dimmed outside the clip; lighter once the whole clip is off the strip.
            let off = end < 0. || start > width;
            let dim = sem.role.ground.opacity(if off { 0.3 } else { 0.58 });
            window.paint_quad(fill(rect(origin, 0., TOP, start, FILM), dim));
            window.paint_quad(fill(rect(origin, end, TOP, width - end, FILM), dim));
        });
        let accent = sem.role.accent;
        window.paint_quad(fill(rect(origin, start, TOP, end - start, 3.), accent));
        window.paint_quad(fill(
            rect(origin, start, TOP + BAND - 3., end - start, 3.),
            accent,
        ));
        window.paint_quad(fill(
            rect(origin, start, TOP + FILM, end - start, BAND - FILM),
            accent.opacity(0.22),
        ));
        for (which, at) in [(End::Start, start), (End::End, end)] {
            handle(scene, sem, origin, which, at, window);
        }
    });
    let head = x(clip.head);
    if (-2. ..=width + 2.).contains(&head) {
        for (color, wide, radius) in [(sem.role.surface, 5., 9.5), (sem.role.text, 3., 7.5)] {
            window.paint_quad(
                fill(rect(origin, head - wide / 2., TOP, wide, BAND), color)
                    .corner_radii(px(wide / 2.)),
            );
            window.paint_quad(
                fill(
                    rect(
                        origin,
                        head - radius,
                        TOP - radius,
                        radius * 2.,
                        radius * 2.,
                    ),
                    color,
                )
                .corner_radii(px(radius)),
            );
        }
    }
    for (_, at) in marks(span, clip.max, f64::from(width)) {
        window.paint_quad(fill(
            rect(origin, at as f32 - 0.5, TOP + BAND + 2., 1., 4.),
            sem.role.text_secondary,
        ));
    }
}

fn film(scene: &Scene, sem: &Sem, origin: Point<Pixels>, width: f32, window: &mut Window) {
    let drawn = &scene.drawn;
    if drawn.stills.is_empty() {
        window.paint_quad(fill(
            rect(origin, 0., TOP, width, FILM),
            sem.role.text.opacity(0.06),
        ));
        return;
    }
    let max = scene.clip.max;
    pieces(
        &scene.window,
        max,
        f64::from(width),
        (96., 1.),
        &mut |at, step, x0, x1| {
            let stills = &drawn.stills;
            let x = |at: f64| scene.window.x_of(at, f64::from(width)) as f32;
            for (index, from, to) in shown(stills.len(), |i| stills[i].at, at, at + step) {
                let DrawnStill {
                    width: w,
                    height: h,
                    image,
                    ..
                } = &stills[index];
                let right = if to < at + step { x(to) } else { x1 + 0.6 };
                let left = if from > at { x(from) } else { x0 };
                let cell = rect(origin, left, TOP, right - left, FILM);
                // Cover the piece, cropped about the middle.
                let scale = ((x1 - x0) / w).max(FILM / h);
                let (wide, tall) = (w * scale, h * scale);
                let picture = rect(
                    origin,
                    x0 + (x1 - x0 - wide) / 2.,
                    TOP + (FILM - tall) / 2.,
                    wide,
                    tall,
                );
                window.with_content_mask(Some(ContentMask { bounds: cell }), |window| {
                    let _ = window.paint_image(
                        picture,
                        picture,
                        Corners::default(),
                        image.clone(),
                        0,
                        false,
                    );
                });
            }
        },
    );
}

/// Which of `count` stills (in the order of their times) the time `from..to` shows, and over
/// which part of it: each from its own moment to the next one's, the first from before its own.
fn shown(
    count: usize,
    at: impl Fn(usize) -> f64,
    from: f64,
    to: f64,
) -> impl Iterator<Item = (usize, f64, f64)> {
    (0..count).filter_map(move |index| {
        let a = if index == 0 {
            from
        } else {
            at(index).max(from)
        };
        let b = if index + 1 < count {
            at(index + 1).min(to)
        } else {
            to
        };
        (a < b).then_some((index, a, b))
    })
}

fn loudness(scene: &Scene, sem: &Sem, origin: Point<Pixels>, width: f32, window: &mut Window) {
    let (top, height) = (TOP + FILM + 2., BAND - FILM - 5.);
    let clip = &scene.clip;
    pieces(
        &scene.window,
        clip.max,
        f64::from(width),
        (9., 0.125),
        &mut |at, step, x0, x1| {
            let level = scene.drawn.level(at, at + step, clip.max);
            let tall = (level * height).clamp(3., height);
            let wide = ((x1 - x0) * 0.55).clamp(1.5, 3.);
            let middle = at + step / 2.;
            let color = if middle >= clip.start && middle <= clip.end {
                sem.role.text
            } else {
                sem.role.text_dim
            };
            window.paint_quad(
                fill(
                    rect(
                        origin,
                        (x0 + x1 - wide) / 2.,
                        top + (height - tall) / 2.,
                        wide,
                        tall,
                    ),
                    color,
                )
                .corner_radii(px(wide / 2.)),
            );
        },
    );
}

fn handle(
    scene: &Scene,
    sem: &Sem,
    origin: Point<Pixels>,
    which: End,
    at: f32,
    window: &mut Window,
) {
    let start = which == End::Start;
    let left = if start { at - END_WIDTH as f32 } else { at };
    let body = rect(origin, left, TOP, END_WIDTH as f32, BAND);
    let round = |on: bool| px(if on { 10. } else { 0. });
    let corners = Corners {
        top_left: round(start),
        bottom_left: round(start),
        top_right: round(!start),
        bottom_right: round(!start),
    };
    window.paint_quad(fill(body, sem.role.accent).corner_radii(corners));
    if scene.held == Some(which) {
        window.paint_quad(fill(body, sem.role.on_accent.opacity(0.18)).corner_radii(corners));
    }
    if scene.focused == Some(which) {
        let ring = rect(
            origin,
            left + 3.,
            TOP + 3.,
            END_WIDTH as f32 - 6.,
            BAND - 6.,
        );
        window.paint_quad(quad(
            ring,
            px(5.),
            transparent_black(),
            px(2.),
            sem.role.on_accent,
            BorderStyle::default(),
        ));
    }
    let middle = origin + point(px(left + END_WIDTH as f32 / 2.), px(TOP + BAND / 2.));
    let toward = px(if start { -2.5 } else { 2.5 });
    let mut chevron = PathBuilder::stroke(px(2.6));
    chevron.move_to(middle + point(-toward, px(-5.)));
    chevron.line_to(middle + point(toward, px(0.)));
    chevron.line_to(middle + point(-toward, px(5.)));
    if let Ok(path) = chevron.build() {
        window.paint_path(path, sem.role.on_accent);
    }
}

/// The bar over a zoomed-in timeline, in `bounds` (44 high): the whole replay, the clip, the
/// part in view and the playhead.
pub(super) fn position_bar(
    scene: &Scene,
    held: bool,
    sem: &Sem,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    let width = f32::from(bounds.size.width);
    let (origin, clip) = (bounds.origin, &scene.clip);
    let at = |time: f64| (time / clip.max).clamp(0., 1.) as f32 * width;
    window
        .paint_quad(fill(rect(origin, 0., 19., width, 6.), sem.role.hairline).corner_radii(px(3.)));
    let left = at(clip.start);
    window.paint_quad(
        fill(
            rect(origin, left, 19., (at(clip.end) - left).max(4.), 6.),
            sem.role.accent,
        )
        .corner_radii(px(2.)),
    );
    let (left, wide) = view_box(&scene.window, clip.max, f64::from(width));
    window.paint_quad(quad(
        rect(origin, left as f32, 12., wide as f32, 20.),
        px(7.),
        sem.role.text_secondary.opacity(0.22),
        px(2.),
        if held {
            sem.role.text
        } else {
            sem.role.text_secondary
        },
        BorderStyle::default(),
    ));
    window.paint_quad(fill(
        rect(origin, at(clip.head) - 1., 17., 2., 10.),
        sem.role.text,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn still(bytes: &Arc<[u8]>, at_ms: u64) -> FilmStill {
        FilmStill {
            at_ms,
            width: 1,
            height: 1,
            bgra: bytes.clone(),
        }
    }

    fn drawn(stills: Vec<FilmStill>, before: &Drawn) -> Drawn {
        let overview = ReplayOverview {
            stills,
            loudness: Vec::new(),
        };
        Drawn::new(overview, before)
    }

    #[test]
    fn a_still_keeps_its_image_until_it_is_no_longer_drawn() {
        let (a, b): (Arc<[u8]>, Arc<[u8]>) = (Arc::from([0; 4]), Arc::from([1; 4]));
        let first = drawn(vec![still(&a, 0), still(&b, 9)], &Drawn::default());
        // Moved in time, one gone.
        let second = drawn(vec![still(&a, 5)], &first);
        assert!(Arc::ptr_eq(&first.stills[0].image, &second.stills[0].image));
        let gone = first.gone(&second);
        assert_eq!(gone.len(), 1);
        assert!(Arc::ptr_eq(&gone[0], &first.stills[1].image));
        assert_eq!(second.gone(&Drawn::default()).len(), 1);
    }

    #[test]
    fn a_still_is_drawn_from_its_moment_to_the_next() {
        let times = [1.0, 4.0, 4.0, 8.0];
        let at = |from, to| shown(times.len(), |i| times[i], from, to).collect::<Vec<_>>();
        // The first also from before its own moment.
        assert_eq!(at(0., 2.), [(0, 0., 2.)]);
        // Not the nearer one at 4 until its moment, and the later of two at the same one.
        assert_eq!(at(3., 3.5), [(0, 3., 3.5)]);
        assert_eq!(at(2., 6.), [(0, 2., 4.), (2, 4., 6.)]);
        assert_eq!(at(7., 12.), [(2, 7., 8.), (3, 8., 12.)]);
        assert_eq!(shown(0, |_| 0., 0., 1.).count(), 0);
    }
}
