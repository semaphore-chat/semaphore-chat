//! What the trimmer says: its times, lengths and notes, the same on every client.

use super::{Clip, Moved, tenth};

/// "4:06.0".
pub fn time(seconds: f64) -> String {
    let tenths = (seconds.max(0.) * 10.).round() as u64;
    format!("{}:{:02}.{}", tenths / 600, tenths % 600 / 10, tenths % 10)
}

/// "4:06", on the ruler and in "kept".
pub fn whole_time(seconds: f64) -> String {
    let full = time(seconds);
    full[..full.len() - 2].to_owned()
}

/// "20 s", "10.4 s", "1 min", "5 min 54 s".
pub fn span(seconds: f64) -> String {
    let seconds = tenth(seconds);
    if seconds < 60. {
        if (seconds.fract()).abs() > 1e-6 {
            format!("{seconds:.1} s")
        } else {
            format!("{seconds:.0} s")
        }
    } else {
        let whole = seconds.round() as u64;
        match whole % 60 {
            0 => format!("{} min", whole / 60),
            rest => format!("{} min {rest} s", whole / 60),
        }
    }
}

/// "5 min 54 s ago", or "the newest moment".
pub fn ago(at: f64, max: f64) -> String {
    let back = (max - at).round();
    if back < 1. {
        "the newest moment".to_owned()
    } else {
        format!("{} ago", span(back))
    }
}

/// The picture's note after "Start here" or "End here" had to move the other end.
pub fn moved_note(moved: Moved) -> Option<&'static str> {
    match moved {
        Moved::One => None,
        Moved::RanToEnd => Some("The old end came before this, so the clip runs to the end."),
        Moved::FromStart => Some("The old start came after this, so the clip starts at 0:00."),
    }
}

/// What the look-through slider is read as: "4:00.0, 6 min ago, in your clip".
pub fn head_value(clip: &Clip) -> String {
    let inside = if clip.contains(clip.head) {
        ", in your clip"
    } else {
        ""
    };
    format!("{}, {}{inside}", time(clip.head), ago(clip.head, clip.max))
}

/// What an end's slider is read as: "7:52.1, clip is 11.1 s".
pub fn end_value(at: f64, clip: &Clip) -> String {
    format!("{}, clip is {}", time(at), span(clip.length()))
}

/// Said when the zoom button is pressed.
pub fn shows(from: f64, to: f64) -> String {
    format!(
        "The timeline shows {} to {}",
        whole_time(from),
        whole_time(to)
    )
}

/// "about 8 MB".
pub fn about_megabytes(bytes: u64) -> String {
    format!("about {} MB", (bytes as f64 / 1e6).round().max(1.) as u64)
}

pub const PICTURE_TIP: &str = "Drag the picture to look around";
