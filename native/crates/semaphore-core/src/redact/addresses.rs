//! Network addresses out of text: IPv4 and IPv6 (also partly masked, as libwebrtc prints them)
//! and `host:port` pairs. The desktop app's log sink runs every line through
//! [`redact_addresses`], and the voice diagnostics report runs its messages through it.

use std::borrow::Cow;

/// What replaces a network address, and an address with its port.
const ADDRESS: &str = "<addr>";
const ADDRESS_PORT: &str = "<addr>:<port>";

/// Redacts network addresses from `text`. An address written with a port keeps the pair's shape,
/// `<addr>:<port>`; everything else on the line, such as candidate types and protocols, stays.
pub fn redact_addresses(text: &str) -> Cow<'_, str> {
    if !text.contains(['.', ':']) {
        return Cow::Borrowed(text);
    }
    let mut out: Option<String> = None;
    let mut copied = 0;
    let mut at = 0;
    while at < text.len() {
        let Some((end, replacement)) = address_at(text, at) else {
            at += 1;
            continue;
        };
        let out = out.get_or_insert_with(|| String::with_capacity(text.len()));
        out.push_str(&text[copied..at]);
        out.push_str(replacement);
        copied = end;
        at = end;
    }
    match out {
        None => Cow::Borrowed(text),
        Some(mut out) => {
            out.push_str(&text[copied..]);
            Cow::Owned(out)
        }
    }
}

/// The address (and port) starting at `at`, if one does.
fn address_at(text: &str, at: usize) -> Option<(usize, &'static str)> {
    let bytes = text.as_bytes();
    if let Some(previous) = at.checked_sub(1).map(|index| bytes[index])
        && (previous.is_ascii_alphanumeric() || matches!(previous, b'.' | b'_' | b'-'))
    {
        return None;
    }
    if bytes[at] == b'[' {
        let end = bracket_ipv6_end(bytes, at)?;
        return Some(with_port(bytes, end));
    }
    if let Some(end) = ipv4_end(bytes, at) {
        return Some(with_port(bytes, end));
    }
    if let Some(end) = ipv6_end(bytes, at) {
        return Some(with_port(bytes, end));
    }
    host_port_end(bytes, at).map(|end| (end, ADDRESS_PORT))
}

/// `<addr>` or `<addr>:<port>`, depending on whether a port follows `end`.
fn with_port(bytes: &[u8], end: usize) -> (usize, &'static str) {
    match port_end(bytes, end) {
        Some(end) => (end, ADDRESS_PORT),
        None => (end, ADDRESS),
    }
}

/// The index just past `[<ipv6>]` starting at `at`.
fn bracket_ipv6_end(bytes: &[u8], at: usize) -> Option<usize> {
    let close = at
        + 1
        + bytes[at + 1..]
            .iter()
            .take(64)
            .position(|byte| *byte == b']')?;
    (ipv6_end(bytes, at + 1)? == close).then_some(close + 1)
}

/// The index just past an IPv4 address starting at `at`. A masked octet is a run of `x`, `X`
/// or `*`, of any length (`1.2.3.xxx`).
fn ipv4_end(bytes: &[u8], at: usize) -> Option<usize> {
    let mut index = at;
    for octet in 0..4 {
        if octet > 0 {
            if bytes.get(index) != Some(&b'.') {
                return None;
            }
            index += 1;
        }
        match *bytes.get(index)? {
            b'x' | b'X' | b'*' => {
                while bytes
                    .get(index)
                    .is_some_and(|byte| matches!(byte, b'x' | b'X' | b'*'))
                {
                    index += 1;
                }
            }
            byte if byte.is_ascii_digit() => {
                let start = index;
                let mut value = 0u32;
                while let Some(byte) = bytes.get(index).filter(|byte| byte.is_ascii_digit()) {
                    if index - start >= 3 {
                        return None;
                    }
                    value = value * 10 + u32::from(*byte - b'0');
                    index += 1;
                }
                if value > 255 {
                    return None;
                }
            }
            _ => return None,
        }
    }
    if continues_number(bytes, index) {
        return None;
    }
    Some(index)
}

/// Whether `byte` starts or continues an IPv6 group: a hex digit, or a mask letter.
fn is_group_byte(byte: u8) -> bool {
    byte.is_ascii_hexdigit() || matches!(byte, b'x' | b'X')
}

/// The index just past an IPv6 address starting at `at`, full or `::`-compressed, with an optional
/// dotted-quad tail. A group may be masked with `x`/`X`, as libwebrtc prints it.
fn ipv6_end(bytes: &[u8], at: usize) -> Option<usize> {
    // Two groups immediately to the left mean this start is inside a longer colon-hex run (a
    // DTLS fingerprint, say): redact the run or nothing, never its tail.
    if at >= 2 && bytes[at - 1] == b':' {
        let mut group = at - 1;
        while group > 0 && is_group_byte(bytes[group - 1]) {
            group -= 1;
        }
        if group < at - 1
            && group >= 2
            && bytes[group - 1] == b':'
            && is_group_byte(bytes[group - 2])
        {
            return None;
        }
    }
    let mut index = at;
    let mut groups = 0usize;
    let mut compressed = false;
    if bytes.get(index) == Some(&b':') {
        if bytes.get(index + 1) != Some(&b':') {
            return None;
        }
        compressed = true;
        index += 2;
        if index == bytes.len() {
            return Some(index);
        }
    }
    loop {
        if let Some(end) = ipv4_end(bytes, index)
            && bytes.get(end) != Some(&b':')
        {
            groups += 2;
            index = end;
            break;
        }
        index = ipv6_group_end(bytes, index)?;
        groups += 1;
        if bytes.get(index) != Some(&b':') {
            break;
        }
        if bytes.get(index + 1) == Some(&b':') {
            if compressed {
                return None;
            }
            compressed = true;
            index += 2;
            if index == bytes.len() {
                break;
            }
            // `2001:db8::` is the whole address when a non-group byte follows.
            if !is_group_byte(bytes[index]) {
                break;
            }
        } else {
            // Eight groups and then `:<port>`: the port follows the address rather than being a
            // ninth group.
            if !compressed
                && groups == 8
                && let Some(port) = port_end(bytes, index)
            {
                // A colon-hex run after the port means those eight groups were the tail of a
                // longer run: leave the whole run alone.
                if bytes.get(port) == Some(&b':')
                    && bytes.get(port + 1).is_some_and(|byte| is_group_byte(*byte))
                {
                    return None;
                }
                return Some(index);
            }
            index += 1;
            if index == bytes.len() {
                return None;
            }
        }
        if groups > 8 {
            return None;
        }
    }
    if compressed {
        if groups >= 8 {
            return None;
        }
    } else if groups != 8 {
        return None;
    }
    if bytes
        .get(index)
        .is_some_and(|byte| byte.is_ascii_alphanumeric())
    {
        return None;
    }
    if bytes.get(index) == Some(&b'.')
        && bytes
            .get(index + 1)
            .is_some_and(|next| next.is_ascii_alphanumeric())
    {
        return None;
    }
    Some(index)
}

/// The index just past one IPv6 group starting at `at`: one to four hex digits, or a masking
/// run of `x`/`X`.
fn ipv6_group_end(bytes: &[u8], at: usize) -> Option<usize> {
    match bytes.get(at)? {
        b'x' | b'X' => {
            let mut index = at + 1;
            while bytes
                .get(index)
                .is_some_and(|byte| matches!(byte, b'x' | b'X'))
            {
                index += 1;
            }
            Some(index)
        }
        _ => hex_group_end(bytes, at),
    }
}

/// The index just past one to four hex digits starting at `at`.
fn hex_group_end(bytes: &[u8], at: usize) -> Option<usize> {
    let mut index = at;
    while index < bytes.len() && bytes[index].is_ascii_hexdigit() {
        index += 1;
        if index - at > 4 {
            return None;
        }
    }
    (index > at).then_some(index)
}

/// Source-file extensions: `connection.cc:1234` is a location, not a host and its port.
const SOURCE_EXTENSIONS: &[&str] = &[
    "cc", "h", "hh", "hpp", "cpp", "cxx", "c", "mm", "m", "rs", "java", "kt", "go", "py", "js",
    "ts", "swift",
];

/// Whether `label` is a source-file extension.
fn is_source_extension(label: &[u8]) -> bool {
    SOURCE_EXTENSIONS
        .iter()
        .any(|extension| extension.as_bytes().eq_ignore_ascii_case(label))
}

/// The index just past a host name and its port starting at `at`.
fn host_port_end(bytes: &[u8], at: usize) -> Option<usize> {
    let mut index = at;
    while index < bytes.len()
        && (bytes[index].is_ascii_alphanumeric() || matches!(bytes[index], b'.' | b'-'))
    {
        index += 1;
        if index - at > 253 {
            return None;
        }
    }
    let host = &bytes[at..index];
    if !host.iter().any(|byte| byte.is_ascii_alphabetic()) {
        return None;
    }
    if !host.contains(&b'.') && !host.eq_ignore_ascii_case(b"localhost") {
        return None;
    }
    if is_source_extension(host.rsplit(|byte| *byte == b'.').next().unwrap_or_default()) {
        return None;
    }
    port_end(bytes, index)
}

/// The index just past `:<port>` starting at `at`, if a port is there.
fn port_end(bytes: &[u8], at: usize) -> Option<usize> {
    if bytes.get(at) != Some(&b':') {
        return None;
    }
    let mut index = at + 1;
    let start = index;
    let mut value = 0u32;
    while let Some(byte) = bytes.get(index).filter(|byte| byte.is_ascii_digit()) {
        if index - start >= 5 {
            return None;
        }
        value = value * 10 + u32::from(*byte - b'0');
        index += 1;
    }
    if index == start || value == 0 || value > 65535 || continues_number(bytes, index) {
        return None;
    }
    Some(index)
}

/// Whether the bytes at `end` continue a number or an address (`1.2.3.4.5`, `1.2.3.4:80.5`).
fn continues_number(bytes: &[u8], end: usize) -> bool {
    match bytes.get(end) {
        Some(byte) if byte.is_ascii_alphanumeric() => true,
        Some(b'.') => bytes
            .get(end + 1)
            .is_some_and(|next| next.is_ascii_alphanumeric()),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipv4_addresses_are_redacted() {
        assert_eq!(
            redact_addresses("peer 1.2.3.4 connected"),
            "peer <addr> connected"
        );
        assert_eq!(redact_addresses("1.2.3.4:7880"), "<addr>:<port>");
        assert_eq!(redact_addresses("192.168.0.10:51000"), "<addr>:<port>");
        assert_eq!(
            redact_addresses("srflx 1.2.3.x:5000"),
            "srflx <addr>:<port>"
        );
        assert_eq!(redact_addresses("masked 1.2.3.*"), "masked <addr>");
        assert_eq!(redact_addresses("10.x.0.255"), "<addr>");
        assert_eq!(redact_addresses("255.255.255.255"), "<addr>");
        // A sentence's full stop after the port is not part of it.
        assert_eq!(redact_addresses("to 1.2.3.4:7880."), "to <addr>:<port>.");
        // A mask may be any number of characters.
        assert_eq!(redact_addresses("1.2.3.xxx"), "<addr>");
        assert_eq!(redact_addresses("1.2.3.**"), "<addr>");
        assert_eq!(redact_addresses("10.0.x.*"), "<addr>");
        // Three parts is a version, an octet over 255 isn't an address, five parts is neither.
        assert_eq!(redact_addresses("1.2.3"), "1.2.3");
        assert_eq!(redact_addresses("1.2.3.456"), "1.2.3.456");
        assert_eq!(redact_addresses("1.2.3.4.5"), "1.2.3.4.5");
    }

    #[test]
    fn ipv6_addresses_are_redacted() {
        assert_eq!(redact_addresses("2001:db8:0:0:0:0:0:1"), "<addr>");
        assert_eq!(redact_addresses("2001:db8::1"), "<addr>");
        assert_eq!(redact_addresses("::1"), "<addr>");
        assert_eq!(redact_addresses("::"), "<addr>");
        assert_eq!(redact_addresses("fe80::1%eth0"), "<addr>%eth0");
        assert_eq!(redact_addresses("[2001:db8::1]:7880"), "<addr>:<port>");
        assert_eq!(redact_addresses("[::1]:7880"), "<addr>:<port>");
        assert_eq!(redact_addresses("mapped ::ffff:192.0.2.1"), "mapped <addr>");
        // libwebrtc masks the last five groups of an IPv6 address: `x` stands for a group.
        assert_eq!(redact_addresses("2001:db8:1:x:x:x:x:x"), "<addr>");
        assert_eq!(redact_addresses("2001:DB8:1:X:X:X:X:X"), "<addr>");
        assert_eq!(
            redact_addresses("Cand[1:udp:16843009:2001:db8:1:x:x:x:x:x:5000:typ host]"),
            "Cand[1:udp:16843009:<addr>:<port>:typ host]"
        );
        assert_eq!(
            redact_addresses("[2001:db8:1:x:x:x:x:x]:5000"),
            "<addr>:<port>"
        );
        // A compressed address may end at `::`.
        assert_eq!(redact_addresses("2001:db8::"), "<addr>");
        assert_eq!(redact_addresses("from 2001:db8:: on"), "from <addr> on");
        assert_eq!(redact_addresses("[2001:db8::]:5000"), "<addr>:<port>");
        // Six colon-separated pairs are a MAC address, and two groups are not an address.
        assert_eq!(redact_addresses("aa:bb:cc:dd:ee:ff"), "aa:bb:cc:dd:ee:ff");
        assert_eq!(redact_addresses("dead:beef"), "dead:beef");
    }

    #[test]
    fn a_dtls_fingerprint_is_left_whole() {
        // Thirty-two groups: no IPv6 address has more than eight, and no tail of it may pass as
        // one, whether the last groups are letters or digits.
        let fingerprints = [
            "a=fingerprint:sha-256 \
             AB:CD:EF:01:23:45:67:89:12:34:56:78:9A:BC:DE:F0:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF:00",
            "a=fingerprint:sha-256 \
             AB:CD:EF:01:23:45:67:89:AB:CD:EF:01:23:45:67:89:AB:CD:EF:01:23:45:67:89:AB:CD:EF:01:23:45:67:89",
        ];
        for fingerprint in fingerprints {
            assert_eq!(redact_addresses(fingerprint), fingerprint);
        }
    }

    #[test]
    fn hosts_with_ports_are_redacted() {
        assert_eq!(redact_addresses("lk.example.org:7880"), "<addr>:<port>");
        assert_eq!(
            redact_addresses("https://chat.example.org:8443/api"),
            "https://<addr>:<port>/api"
        );
        assert_eq!(redact_addresses("localhost:3000"), "<addr>:<port>");
        assert_eq!(redact_addresses("turn.example.org:3478"), "<addr>:<port>");
        assert_eq!(redact_addresses("abc123.local:5000"), "<addr>:<port>");
    }

    #[test]
    fn source_locations_are_not_hosts_and_ports() {
        // libwebrtc starts each line with `(file.cc:line): `, and Rust panics carry
        // `file.rs:line:column`.
        for text in [
            "(connection.cc:1234): Conn[1]",
            "(port.cc:421): Port created",
            "(channel.h:88): configured",
            "src/main.rs:42:5",
            "p2p/base/port.cc:900",
            "panicked at crates/semaphore-app/src/main.rs:42:5",
        ] {
            assert_eq!(redact_addresses(text), text, "{text}");
            assert!(
                matches!(redact_addresses(text), Cow::Borrowed(_)),
                "{text} was copied"
            );
        }
    }

    #[test]
    fn an_ice_candidate_keeps_its_types_and_protocols() {
        let line = "Candidate has an unknown component: \
                    Cand[1:udp:16843009:1.2.3.x:5000:typ srflx raddr 0.0.0.0 rport 0]";
        assert_eq!(
            redact_addresses(line),
            "Candidate has an unknown component: \
             Cand[1:udp:16843009:<addr>:<port>:typ srflx raddr <addr> rport 0]"
        );
    }

    #[test]
    fn every_address_on_a_line_is_redacted() {
        assert_eq!(
            redact_addresses("from 10.0.0.5:1000 to [2001:db8::2]:2000, relay 1.2.3.*"),
            "from <addr>:<port> to <addr>:<port>, relay <addr>"
        );
        assert_eq!(
            redact_addresses("Cand[1:udp:1:1.2.3.x:5000:typ host] and 2001:db8::1"),
            "Cand[1:udp:1:<addr>:<port>:typ host] and <addr>"
        );
    }

    #[test]
    fn things_that_are_not_addresses_stay_whole() {
        for text in [
            "version 1.2.3",
            "v1.2.3.4",
            "2026-12-11T12:34:56.789Z",
            "0xdeadbeef",
            "1080p",
            "3440x1440",
            "16:9",
            "std::io::Error",
            "candidate types: host, srflx, relay, prflx",
            "codec VP8:1080",
            "nothing to see",
        ] {
            assert_eq!(redact_addresses(text), text, "{text}");
            assert!(
                matches!(redact_addresses(text), Cow::Borrowed(_)),
                "{text} was copied"
            );
        }
    }
}
