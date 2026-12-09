//! The H.264 level a stream needs: ITU-T H.264 Table A-1's MaxFS, MaxMBPS and
//! MaxBR for Constrained Baseline, and the level an encoder ends up writing.
//!
//! The figures below are checked by hand against Table A-1 (macroblock counts
//! are ceil(width/16) * ceil(height/16)).

use livekit::webrtc::native::h264_level;

/// 1920x1080 is 120x68 = 8160 macroblocks (MaxFS 8192 for level 4), at 30 fps
/// 244,800 MB/s (MaxMBPS 245,760): level 4.0, and the bitrate fits MaxBR.
#[test]
fn level_4_0_covers_1080p30() {
    assert_eq!(
        h264_level::required_level_idc(1920, 1080, 30, 5_400_000),
        40
    );
}

/// 2560x1440 is 160x90 = 14,400 macroblocks, at 60 fps 864,000 MB/s: past
/// level 5.0's 589,824, within level 5.1's 983,040.
#[test]
fn level_5_1_covers_1440p60() {
    assert_eq!(
        h264_level::required_level_idc(2560, 1440, 60, 12_000_000),
        51
    );
}

/// 3440x1440 (ultrawide) is 215x90 = 19,350 macroblocks, at 60 fps 1,161,000
/// MB/s: past level 5.1's 983,040, within level 5.2's 2,073,600.
#[test]
fn ultrawide_1440p60_is_level_5_2() {
    assert_eq!(
        h264_level::required_level_idc(3440, 1440, 60, 17_300_000),
        52
    );
}

/// 3840x2160 is 240x135 = 32,400 macroblocks, at 60 fps 1,944,000 MB/s:
/// within level 5.2's MaxMBPS of 2,073,600.
#[test]
fn level_5_2_covers_4k60() {
    assert_eq!(
        h264_level::required_level_idc(3840, 2160, 60, 20_000_000),
        52
    );
}

/// The same frame at 120 fps is 3,888,000 MB/s: past level 5.2, within level
/// 6.0's 4,177,920.
#[test]
fn level_6_0_covers_4k120() {
    assert_eq!(
        h264_level::required_level_idc(3840, 2160, 120, 40_000_000),
        60
    );
}

/// Level 5.2's MaxFS (36,864 macroblocks) and MaxMBPS (2,073,600) exactly:
/// 4096x2160 is 256x135 = 34,560 at 60 fps.
#[test]
fn the_level_5_2_limits_are_inclusive() {
    assert_eq!(
        h264_level::required_level_idc(4096, 2160, 60, 40_000_000),
        52
    );
    // One more macroblock row at the same rate does not fit.
    assert_eq!(
        h264_level::required_level_idc(4096, 2176, 60, 40_000_000),
        60
    );
}

/// MaxBR for Constrained Baseline: level 3.1 allows 14,000 kbit/s, level 4.0
/// 20,000 and level 5.0 135,000. A small frame at a large bitrate needs the
/// higher level.
#[test]
fn the_bitrate_counts_towards_the_level() {
    assert_eq!(
        h264_level::required_level_idc(1280, 720, 30, 10_000_000),
        31
    );
    assert_eq!(
        h264_level::required_level_idc(1280, 720, 30, 60_000_000),
        50
    );
}

/// Above every level's limits the answer is capped at 6.2.
#[test]
fn the_level_is_capped_at_6_2() {
    assert_eq!(
        h264_level::required_level_idc(7680, 4320, 120, 100_000_000),
        62
    );
}

/// The encoder never goes below what was negotiated, and raises only when the
/// stream needs it.
#[test]
fn the_encoder_level_is_the_higher_of_the_two() {
    assert_eq!(
        h264_level::encoder_level_idc(51, 3440, 1440, 60, 17_300_000, 0),
        52
    );
    // A negotiated 5.2 stays 5.2 for a stream that only needs 4.0.
    assert_eq!(
        h264_level::encoder_level_idc(52, 1920, 1080, 30, 5_400_000, 0),
        52
    );
    // No negotiated level: the stream decides.
    assert_eq!(
        h264_level::encoder_level_idc(0, 3440, 1440, 60, 17_300_000, 0),
        52
    );
    // OpenH264 knows no level above 5.2.
    assert_eq!(
        h264_level::encoder_level_idc(51, 3840, 2160, 120, 40_000_000, 52),
        52
    );
}
