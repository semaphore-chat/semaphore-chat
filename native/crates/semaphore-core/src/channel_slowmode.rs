//! A channel's slow mode: the choices both native apps offer, and the words they show. The server
//! caps it at six hours.

/// The sentence under the slow mode field.
pub const SLOWMODE_HELPER: &str = "How long members wait between messages.";

/// The presets, in their offered order, with their own words.
const PRESETS: [(u32, &str); 14] = [
    (0, "Off"),
    (5, "5 seconds"),
    (10, "10 seconds"),
    (15, "15 seconds"),
    (30, "30 seconds"),
    (60, "1 minute"),
    (120, "2 minutes"),
    (300, "5 minutes"),
    (600, "10 minutes"),
    (900, "15 minutes"),
    (1_800, "30 minutes"),
    (3_600, "1 hour"),
    (7_200, "2 hours"),
    (21_600, "6 hours"),
];

/// "30 seconds", "2 minutes", "1 hour": a preset's own words, else the largest whole unit.
pub fn slowmode_label(seconds: u32) -> String {
    if let Some((_, label)) = PRESETS.iter().find(|(value, _)| *value == seconds) {
        return (*label).to_owned();
    }
    let unit = |n: u32, one: &str| {
        if n == 1 {
            format!("1 {one}")
        } else {
            format!("{n} {one}s")
        }
    };
    if seconds.is_multiple_of(3_600) {
        unit(seconds / 3_600, "hour")
    } else if seconds.is_multiple_of(60) {
        unit(seconds / 60, "minute")
    } else {
        unit(seconds, "second")
    }
}

/// Slow mode's options for a channel set to `current`: the presets, plus `current` in its place
/// when it is none of them (another client set it), so the field never shows blank.
pub fn slowmode_options(current: u32) -> Vec<(u32, String)> {
    let mut options: Vec<(u32, String)> = PRESETS
        .iter()
        .map(|(seconds, label)| (*seconds, (*label).to_owned()))
        .collect();
    if !options.iter().any(|(seconds, _)| *seconds == current) {
        let label = slowmode_label(current);
        let at = options.partition_point(|(seconds, _)| *seconds < current);
        options.insert(at, (current, label));
    }
    options
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Six hours: `UpdateChannelDto`'s `@Max(21600)`.
    const SLOWMODE_MAX: u32 = 21_600;

    #[test]
    fn slowmode_labels_use_the_preset_or_the_largest_whole_unit() {
        assert_eq!(slowmode_label(0), "Off");
        assert_eq!(slowmode_label(30), "30 seconds");
        assert_eq!(slowmode_label(21_600), "6 hours");
        assert_eq!(slowmode_label(1), "1 second");
        assert_eq!(slowmode_label(7), "7 seconds");
        assert_eq!(slowmode_label(180), "3 minutes");
        assert_eq!(slowmode_label(60), "1 minute");
        assert_eq!(slowmode_label(14_400), "4 hours");
        assert_eq!(slowmode_label(90), "90 seconds");
    }

    #[test]
    fn slowmode_options_are_the_presets_plus_an_odd_value_in_its_place() {
        let presets: Vec<u32> = PRESETS.iter().map(|(seconds, _)| *seconds).collect();
        assert_eq!(
            slowmode_options(30)
                .into_iter()
                .map(|(seconds, _)| seconds)
                .collect::<Vec<_>>(),
            presets
        );
        let odd = slowmode_options(45);
        assert_eq!(odd.len(), presets.len() + 1);
        let at = odd
            .iter()
            .position(|(seconds, _)| *seconds == 45)
            .expect("45 is listed");
        assert_eq!(odd[at - 1], (30, "30 seconds".to_owned()));
        assert_eq!(odd[at], (45, "45 seconds".to_owned()));
        assert!(presets.iter().all(|seconds| *seconds <= SLOWMODE_MAX));
    }
}
