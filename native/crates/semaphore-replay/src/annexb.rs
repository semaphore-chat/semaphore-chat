//! H.264 as the encoders give it (NAL units behind start codes) to what MP4 stores (NAL units
//! behind 4-byte lengths). No slice data is touched.

const SPS: u8 = 7;
const PPS: u8 = 8;

/// The NAL units in `data`, without start codes and trailing zeros. Bytes before the first
/// start code are ignored.
pub(crate) fn nals(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut at = start_code(data, 0);
    std::iter::from_fn(move || {
        loop {
            let from = at?;
            let next = start_code(data, from);
            let mut end = next.map_or(data.len(), |next| next - 3);
            while end > from && data[end - 1] == 0 {
                end -= 1;
            }
            at = next;
            if end > from {
                return Some(&data[from..end]);
            }
        }
    })
}

/// The position after the next `00 00 01` at or after `from`.
fn start_code(data: &[u8], from: usize) -> Option<usize> {
    let mut i = from;
    while i + 3 <= data.len() {
        match data[i + 2] {
            1 if data[i] == 0 && data[i + 1] == 0 => return Some(i + 3),
            0 => i += 1,
            _ => i += 3,
        }
    }
    None
}

/// How long the frame is with length prefixes; 0 when it holds no NAL unit.
pub(crate) fn sample_len(data: &[u8]) -> usize {
    nals(data).map(|nal| 4 + nal.len()).sum()
}

/// The frame with length prefixes, into `out`.
pub(crate) fn to_sample(data: &[u8], out: &mut Vec<u8>) {
    out.clear();
    for nal in nals(data) {
        out.extend_from_slice(&(nal.len() as u32).to_be_bytes());
        out.extend_from_slice(nal);
    }
}

/// The profiles whose `avcC` carries the chroma format and bit depths too (ISO 14496-15).
const HIGH_PROFILES: [u8; 4] = [100, 110, 122, 144];

/// Reads an SPS bit by bit, stepping over the `03` that keeps it free of start codes.
struct Bits<'a> {
    data: &'a [u8],
    byte: usize,
    bit: u8,
}

impl Bits<'_> {
    fn bit(&mut self) -> Option<u32> {
        if self.bit == 0 && self.data.get(self.byte.checked_sub(2)?..=self.byte)? == [0, 0, 3] {
            self.byte += 1;
        }
        let bit = (self.data.get(self.byte)? >> (7 - self.bit)) & 1;
        self.bit = (self.bit + 1) % 8;
        self.byte += usize::from(self.bit == 0);
        Some(u32::from(bit))
    }

    /// An unsigned Exp-Golomb number.
    fn number(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        let mut rest = 0u32;
        for _ in 0..zeros {
            rest = rest << 1 | self.bit()?;
        }
        Some(((1u32 << zeros) - 1) + rest)
    }
}

/// Chroma format and the two bit depths less 8, from a High profile SPS.
fn high_fields(sps: &[u8]) -> Option<(u8, u8, u8)> {
    let mut bits = Bits {
        data: sps,
        byte: 4,
        bit: 0,
    };
    bits.number()?; // seq_parameter_set_id
    let chroma = bits.number().filter(|&n| n <= 3)?;
    if chroma == 3 {
        bits.bit()?; // separate_colour_plane_flag
    }
    let luma = bits.number().filter(|&n| n <= 6)?;
    let depth = bits.number().filter(|&n| n <= 6)?;
    Some((chroma as u8, luma as u8, depth as u8))
}

/// The `avcC` payload from a keyframe that carries its SPS and PPS.
pub(crate) fn decoder_config(data: &[u8]) -> Option<Vec<u8>> {
    let find = |kind: u8| {
        nals(data).find(|nal| nal[0] & 0x1f == kind && nal.len() <= usize::from(u16::MAX))
    };
    let sps = find(SPS).filter(|sps| sps.len() >= 4)?;
    let mut all_pps: Vec<&[u8]> = Vec::new();
    for nal in nals(data) {
        let fits = nal[0] & 0x1f == PPS && nal.len() <= usize::from(u16::MAX);
        if fits && !all_pps.contains(&nal) && all_pps.len() < usize::from(u8::MAX) {
            all_pps.push(nal);
        }
    }
    if all_pps.is_empty() {
        return None;
    }
    let mut out = vec![1, sps[1], sps[2], sps[3], 0xff, 0xe1];
    out.extend_from_slice(&(sps.len() as u16).to_be_bytes());
    out.extend_from_slice(sps);
    out.push(all_pps.len() as u8);
    for pps in all_pps {
        out.extend_from_slice(&(pps.len() as u16).to_be_bytes());
        out.extend_from_slice(pps);
    }
    if HIGH_PROFILES.contains(&sps[1]) {
        let (chroma, luma, depth) = high_fields(sps)?;
        // No SPS extensions.
        out.extend_from_slice(&[0xfc | chroma, 0xf8 | luma, 0xf8 | depth, 0]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_and_four_byte_start_codes_and_trailing_zeros() {
        let data = [
            9, 9, 0, 0, 0, 1, 0x67, 1, 0, 0, 1, 0x68, 0, 0, 0, 0, 1, 0x65, 2, 0, 0,
        ];
        let found: Vec<&[u8]> = nals(&data).collect();
        assert_eq!(found, [&[0x67, 1][..], &[0x68], &[0x65, 2]]);
        assert_eq!(sample_len(&data), 6 + 5 + 6);
        let mut out = vec![1];
        to_sample(&data, &mut out);
        assert_eq!(
            out,
            [0, 0, 0, 2, 0x67, 1, 0, 0, 0, 1, 0x68, 0, 0, 0, 2, 0x65, 2]
        );
    }

    #[test]
    fn junk_has_no_nals() {
        for data in [&[][..], &[0], &[0, 0, 1], &[1, 2, 3, 4], &[0, 0, 0, 0, 0]] {
            assert_eq!(nals(data).count(), 0, "{data:?}");
            assert_eq!(sample_len(data), 0);
        }
    }

    #[test]
    fn decoder_config_needs_both_parameter_sets() {
        let sps = [0, 0, 1, 0x67, 0x42, 0xc0, 0x1e];
        let pps = [0, 0, 1, 0x68, 0xce];
        let both = [&sps[..], &pps].concat();
        assert_eq!(
            decoder_config(&both).unwrap(),
            [
                1, 0x42, 0xc0, 0x1e, 0xff, 0xe1, 0, 4, 0x67, 0x42, 0xc0, 0x1e, 1, 0, 2, 0x68, 0xce
            ]
        );
        assert_eq!(decoder_config(&sps), None);
        assert_eq!(decoder_config(&pps), None);
        assert_eq!(decoder_config(&[0, 0, 1, 0x67, 0, 0, 1, 0x68]), None);
    }

    #[test]
    fn high_profile_and_every_distinct_pps() {
        // 4:2:0, 8 bits: the SPS says `1 010 1 1`.
        let sps = [0, 0, 1, 0x67, 100, 0, 0x1f, 0xac];
        let (one, two) = ([0, 0, 1, 0x68, 0xce], [0, 0, 1, 0x68, 0xee]);
        let data = [&sps[..], &one, &two, &one].concat();
        assert_eq!(
            decoder_config(&data).unwrap(),
            [
                1, 100, 0, 0x1f, 0xff, 0xe1, 0, 5, 0x67, 100, 0, 0x1f, 0xac, 2, 0, 2, 0x68, 0xce,
                0, 2, 0x68, 0xee, 0xfd, 0xf8, 0xf8, 0
            ]
        );
        // Cut off before the bit depths.
        let short = [&[0, 0, 1, 0x67, 100, 0, 0x1f][..], &one].concat();
        assert_eq!(decoder_config(&short), None);
    }
}
