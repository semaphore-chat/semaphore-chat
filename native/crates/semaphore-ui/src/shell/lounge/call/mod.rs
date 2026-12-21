//! The Lounge frame's call slot (design §3.5-3.6, §5), the native side of
//! `frontend/src/shell/lounge/pieces/call/`: in a call, the call surface (when there is video to
//! offer or your own share) above the call bar; out of a call, the voice notice. The kit's
//! CallStack arranges them. Away from the call view while watching a stream, the floating call
//! card ([`CallCard`]) plays it over the window and the surface drops its picture.

mod bar;
mod card;
mod notice;
#[cfg(feature = "stories")]
pub mod stories;
mod surface;
#[cfg(test)]
mod tests;

pub use bar::{
    CallBar, CallBarLine, CallBarModel, CallPhase, LineTone, MicMode, call_bar_line,
    mic_unavailable_reason,
};
pub use card::{
    BottomClear, CARD_DEFAULT_WIDTH, CARD_MAX_WIDTH, CARD_MIN_WIDTH, CallCard, CallCardEvent,
    CallCardModel, CardCorner, CardPlace, CardStream, PILL_HEIGHT, PILL_WIDTH, Toward, card_footer,
    card_height, card_label, card_origin, card_size, fit_width, max_width, nearest_corner, resized,
};
pub use notice::{
    NoticeSeverity, VoiceNoticeBar, VoiceNoticeModel, ended_notice, join_failed_notice,
};
pub use surface::{
    CallSurface, OFFERED_ROWS, SurfaceActions, SurfaceTile, TileKind, WatchAct, offer_status,
    offered_summary, shows_surface, shows_surface_beside_card, surface_tiles, tile_label,
    watching_more,
};
