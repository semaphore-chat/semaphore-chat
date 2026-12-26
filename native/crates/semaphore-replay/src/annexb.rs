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

/// The `avcC` payload from a keyframe that carries its SPS and PPS.
pub(crate) fn decoder_config(data: &[u8]) -> Option<Vec<u8>> {
    let find = |kind: u8| {
        nals(data).find(|nal| nal[0] & 0x1f == kind && nal.len() <= usize::from(u16::MAX))
    };
    let sps = find(SPS).filter(|sps| sps.len() >= 4)?;
    let pps = find(PPS)?;
    let mut out = vec![1, sps[1], sps[2], sps[3], 0xff, 0xe1];
    out.extend_from_slice(&(sps.len() as u16).to_be_bytes());
    out.extend_from_slice(sps);
    out.push(1);
    out.extend_from_slice(&(pps.len() as u16).to_be_bytes());
    out.extend_from_slice(pps);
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
}
