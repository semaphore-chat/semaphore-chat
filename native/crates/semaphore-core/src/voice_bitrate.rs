//! A voice channel's microphone bitrate (`voiceBitrateKbps`): the rate a call sends at, the choices
//! the channel's settings offer and their words. The web's `data/channelAdmin.ts` says the same.

/// The label of the field in a voice channel's settings.
pub const VOICE_BITRATE_LABEL: &str = "Bitrate";

/// What the field offers for a channel that sets no rate.
pub const VOICE_BITRATE_DEFAULT: &str = "Default";

const CHOICES: [u32; 10] = [8, 16, 32, 48, 64, 96, 128, 192, 256, 384];

/// A wire value as a rate: `None` when unset, and when it is no rate at all.
pub fn channel_bitrate_kbps(wire: Option<i64>) -> Option<u32> {
    wire.and_then(|kbps| u32::try_from(kbps).ok())
        .filter(|kbps| *kbps > 0)
}

/// What a microphone is sent at, in bits a second: the channel's rate, else the person's own
/// quality preset's. DM calls have no channel rate.
pub fn voice_bitrate_bps(channel_kbps: Option<u32>, preset_bps: u64) -> u64 {
    channel_kbps.map_or(preset_bps, |kbps| u64::from(kbps) * 1000)
}

/// "64 kbps", or "Default".
pub fn voice_bitrate_choice_label(kbps: Option<u32>) -> String {
    kbps.map_or_else(
        || VOICE_BITRATE_DEFAULT.to_owned(),
        |kbps| format!("{kbps} kbps"),
    )
}

/// The field's options in order: Default, the offered rates, and each of `others` (a stored or
/// picked rate another client set) in its place.
pub fn voice_bitrate_options(others: &[Option<u32>]) -> Vec<(Option<u32>, String)> {
    let mut rates: Vec<u32> = CHOICES
        .into_iter()
        .chain(others.iter().flatten().copied())
        .collect();
    rates.sort_unstable();
    rates.dedup();
    std::iter::once(None)
        .chain(rates.into_iter().map(Some))
        .map(|kbps| (kbps, voice_bitrate_choice_label(kbps)))
        .collect()
}

/// What one listener downloads in an hour of one person talking, in MB. An upper bound, true of
/// every app: redundant audio doubles the data up to 192 kbps (above that it no longer fits), the
/// encoders send at most about 256 kbps of voice, and packet headers add about 20 kbps.
pub fn voice_megabytes_per_hour(kbps: u32) -> u64 {
    let kbps = u64::from(kbps);
    let audio = if kbps <= 192 { 2 * kbps } else { kbps.min(256) };
    (audio + 20).saturating_mul(45).saturating_add(50) / 100
}

/// The words under a voice channel's Bitrate field.
pub fn voice_bitrate_help(kbps: Option<u32>) -> String {
    let Some(kbps) = kbps else {
        return "Everyone sends their voice at the quality picked in their own Voice & video \
                settings."
            .to_owned();
    };
    let cap = if kbps > 256 {
        " At most about 256 kbps of voice is sent."
    } else {
        ""
    };
    format!(
        "Everyone in this channel sends their voice at this rate. Higher sounds better: each \
         listener uses up to about {} MB an hour for each person talking.{cap} Changes apply \
         right away.",
        voice_megabytes_per_hour(kbps)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_channels_rate_wins_over_the_presets() {
        assert_eq!(voice_bitrate_bps(None, 96_000), 96_000);
        assert_eq!(voice_bitrate_bps(Some(8), 96_000), 8_000);
        assert_eq!(voice_bitrate_bps(Some(384), 48_000), 384_000);
    }

    #[test]
    fn a_wire_value_that_is_no_rate_is_unset() {
        assert_eq!(channel_bitrate_kbps(None), None);
        assert_eq!(channel_bitrate_kbps(Some(0)), None);
        assert_eq!(channel_bitrate_kbps(Some(-1)), None);
        assert_eq!(channel_bitrate_kbps(Some(64)), Some(64));
    }

    #[test]
    fn options_start_with_default_and_keep_odd_rates_in_their_place() {
        let plain = voice_bitrate_options(&[None]);
        assert_eq!(plain.len(), 11);
        assert_eq!(plain[0], (None, "Default".to_owned()));
        assert_eq!(plain[10], (Some(384), "384 kbps".to_owned()));
        let odd = voice_bitrate_options(&[Some(72), Some(64), Some(72)]);
        assert_eq!(odd.len(), 12);
        assert_eq!(odd[5].0, Some(64));
        assert_eq!(odd[6].0, Some(72));
    }

    #[test]
    fn the_words_are_the_webs() {
        assert_eq!(voice_megabytes_per_hour(64), 67);
        assert_eq!(voice_megabytes_per_hour(96), 95);
        assert_eq!(voice_megabytes_per_hour(192), 182);
        assert_eq!(voice_megabytes_per_hour(256), 124);
        assert_eq!(voice_megabytes_per_hour(384), 124);
        assert_eq!(
            voice_bitrate_help(None),
            "Everyone sends their voice at the quality picked in their own Voice & video settings."
        );
        assert_eq!(
            voice_bitrate_help(Some(64)),
            "Everyone in this channel sends their voice at this rate. Higher sounds better: each \
             listener uses up to about 67 MB an hour for each person talking. Changes apply right \
             away."
        );
        assert!(
            voice_bitrate_help(Some(384))
                .contains("talking. At most about 256 kbps of voice is sent. Changes")
        );
    }
}
