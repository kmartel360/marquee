pub mod blackhole;
pub mod deluge;
pub mod nzbget;
pub mod qbittorrent;
pub mod rtorrent;
pub mod sabnzbd;
pub mod transmission;

/// Extract a lowercase hex BitTorrent infohash from a `magnet:` URI when present.
/// Supports 40-char SHA1 hex, 32-char SHA1 base32 (`xt=urn:btih:...`), and 64-char SHA256 hex (`xt=urn:btmh:1220...`).
pub fn extract_magnet_infohash(raw_url: &str) -> Option<String> {
    let trimmed = raw_url.trim();
    if trimmed.len() < 7 || !trimmed[..7].eq_ignore_ascii_case("magnet:") {
        return None;
    }
    let query = trimmed.split_once('?')?.1;
    for pair in query.split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        if !k.eq_ignore_ascii_case("xt") {
            continue;
        }
        let decoded = url::form_urlencoded::parse(format!("v={v}").as_bytes())
            .next()
            .map(|(_, val)| val.into_owned())
            .unwrap_or_else(|| v.to_string());
        let lower = decoded.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("urn:btih:") {
            let hash = rest.trim();
            if hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Some(hash.to_string());
            }
            if hash.len() == 32
                && let Some(bytes) = decode_base32(hash)
                && bytes.len() == 20
            {
                return Some(bytes.iter().map(|b| format!("{b:02x}")).collect());
            }
        } else if let Some(rest) = lower.strip_prefix("urn:btmh:1220") {
            let hash = rest.trim();
            if hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Some(hash.to_string());
            }
        }
    }
    None
}

fn decode_base32(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity((input.len() * 5) / 8);
    let mut buffer: u32 = 0;
    let mut bits: u8 = 0;
    for b in input.bytes() {
        let val = match b {
            b'a'..=b'z' => b - b'a',
            b'A'..=b'Z' => b - b'A',
            b'2'..=b'7' => b - b'2' + 26,
            _ => return None,
        };
        buffer = (buffer << 5) | u32::from(val);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Some(out)
}
