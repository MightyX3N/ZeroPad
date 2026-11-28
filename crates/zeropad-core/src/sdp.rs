//! SDP and ICE helpers for the Xbox's Remote Play WebRTC connection.

use serde_json::Value;

/// Adds `b=AS:<kbps>` to the video section so the console sends its smallest stream.
/// Tested on a Series X: ~0.3–0.5 Mbit/s with 500 instead of ~29 Mbit/s 4K.
pub fn limit_video_bitrate(sdp: &str, kbps: u32) -> String {
    let eol = if sdp.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out: Vec<String> = Vec::new();
    let mut in_video = false;
    let mut inserted = false;
    let lines: Vec<&str> = sdp.split(eol).collect();
    for (i, line) in lines.iter().enumerate() {
        if line.starts_with("m=") {
            in_video = line.starts_with("m=video");
            inserted = false;
            out.push(line.to_string());
            continue;
        }
        if in_video && !inserted {
            if line.starts_with("b=") {
                out.push(format!("b=AS:{kbps}"));
                inserted = true;
                continue;
            }
            // b= belongs after i= and c= lines.
            if !(line.starts_with("i=") || line.starts_with("c=")) {
                out.push(format!("b=AS:{kbps}"));
                inserted = true;
            }
        }
        if i == lines.len() - 1 && line.is_empty() {
            out.push(String::new());
        } else {
            out.push(line.to_string());
        }
    }
    out.join(eol)
}

/// Asks for stereo game audio, like xbox.com does.
pub fn stereo_audio(sdp: &str) -> String {
    sdp.replace("useinbandfec=1", "useinbandfec=1; stereo=1")
}

/// A remote ICE candidate from the console, ready for `add_ice_candidate`.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteCandidate {
    pub candidate: String,
    pub sdp_mid: Option<String>,
    pub sdp_mline_index: Option<u16>,
}

/// Turns the console's ICE answer into candidates. The console mixes "candidate:..." and
/// "a=candidate:..." forms and adds Teredo addresses; for those, the embedded IPv4 address is
/// added too, as xbox.com does.
pub fn parse_remote_candidates(list: &Value) -> Vec<RemoteCandidate> {
    let mut out = Vec::new();
    for c in list.as_array().cloned().unwrap_or_default() {
        let raw = c["candidate"].as_str().unwrap_or_default().trim();
        if raw.is_empty() || raw.contains("end-of-candidates") {
            continue;
        }
        let line = raw.trim_start_matches("a=").to_string();
        let sdp_mid = c["sdpMid"].as_str().map(|s| s.to_string());
        let sdp_mline_index = c["sdpMLineIndex"].as_u64().map(|n| n as u16);
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() > 4 {
            if let Some((ip, port)) = teredo_ipv4(parts[4]) {
                for (foundation, p) in [("10", 9002u16), ("11", port)] {
                    out.push(RemoteCandidate {
                        candidate: format!("candidate:{foundation} 1 UDP 1 {ip} {p} typ host"),
                        sdp_mid: sdp_mid.clone(),
                        sdp_mline_index,
                    });
                }
            }
        }
        out.push(RemoteCandidate { candidate: line, sdp_mid, sdp_mline_index });
    }
    out
}

/// Teredo (2001:0::/32) addresses carry the client's public IPv4 address and port, inverted.
fn teredo_ipv4(addr: &str) -> Option<(String, u16)> {
    if !addr.starts_with("2001:") {
        return None;
    }
    // Expand "::" so we have 8 groups.
    let groups: Vec<&str> = addr.split(':').collect();
    let mut full: Vec<String> = Vec::new();
    for (i, g) in groups.iter().enumerate() {
        if g.is_empty() && i > 0 && i < groups.len() - 1 {
            let missing = 8 - (groups.len() - 1);
            for _ in 0..missing {
                full.push("0".into());
            }
        } else if !g.is_empty() {
            full.push(g.to_string());
        }
    }
    if full.len() != 8 {
        return None;
    }
    let g = |i: usize| u16::from_str_radix(&full[i], 16).ok();
    let port = !g(5)?;
    let (a, b) = (!g(6)?, !g(7)?);
    let ip = format!("{}.{}.{}.{}", a >> 8, a & 0xff, b >> 8, b & 0xff);
    Some((ip, port))
}

/// Summary like "2× host/ipv4, 1× srflx/ipv4" for logs.
pub fn summarise(candidates: &[String]) -> String {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for c in candidates {
        let parts: Vec<&str> = c.split_whitespace().collect();
        let typ = parts.iter().position(|p| *p == "typ").and_then(|i| parts.get(i + 1)).unwrap_or(&"?");
        let addr = parts.get(4).unwrap_or(&"");
        let kind = if addr.ends_with(".local") { "hidden" } else if addr.contains(':') { "ipv6" } else { "ipv4" };
        let key = format!("{typ}/{kind}");
        match counts.iter_mut().find(|(k, _)| *k == key) {
            Some((_, n)) => *n += 1,
            None => counts.push((key, 1)),
        }
    }
    counts.into_iter().map(|(k, n)| format!("{n}× {k}")).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn bitrate_goes_into_video_section_only() {
        let sdp = "v=0\r\nm=audio 9 UDP 111\r\nc=IN IP4 0.0.0.0\r\na=mid:0\r\nm=video 9 UDP 96\r\nc=IN IP4 0.0.0.0\r\na=mid:1\r\nm=application 9 DTLS\r\na=mid:2\r\n";
        let out = limit_video_bitrate(sdp, 500);
        assert_eq!(out, "v=0\r\nm=audio 9 UDP 111\r\nc=IN IP4 0.0.0.0\r\na=mid:0\r\nm=video 9 UDP 96\r\nc=IN IP4 0.0.0.0\r\nb=AS:500\r\na=mid:1\r\nm=application 9 DTLS\r\na=mid:2\r\n");
    }

    #[test]
    fn bitrate_replaces_existing() {
        let sdp = "m=video 9 UDP 96\nc=IN IP4 0.0.0.0\nb=AS:9000\na=mid:1";
        assert_eq!(limit_video_bitrate(sdp, 500), "m=video 9 UDP 96\nc=IN IP4 0.0.0.0\nb=AS:500\na=mid:1");
    }

    // Candidates as the real Series X sent them (from the protocol test results).
    #[test]
    fn parses_real_console_candidates() {
        let v = json!([
            {"candidate":"candidate:4114999499 1 udp 2122129151 192.168.1.208 9002 typ host generation 0 ufrag YHUa network-id 1","messageType":"iceCandidate","sdpMLineIndex":0,"sdpMid":"0"},
            {"candidate":"a=candidate:1 1 UDP 100 192.168.1.208 9002 typ host ","messageType":"iceCandidate","sdpMLineIndex":0,"sdpMid":"0"},
            {"candidate":"a=candidate:3 1 UDP 1 2001:0:14c9:d102:3087:f3fd:c139:8787 9002 typ host ","messageType":"iceCandidate","sdpMLineIndex":0,"sdpMid":"0"},
            {"candidate":"a=end-of-candidates","messageType":"iceCandidate","sdpMLineIndex":0,"sdpMid":"0"}
        ]);
        let c = parse_remote_candidates(&v);
        assert_eq!(c[0].candidate, "candidate:4114999499 1 udp 2122129151 192.168.1.208 9002 typ host generation 0 ufrag YHUa network-id 1");
        assert_eq!(c[1].candidate, "candidate:1 1 UDP 100 192.168.1.208 9002 typ host");
        // Teredo: two extra IPv4 candidates, then the original.
        assert_eq!(c.len(), 5);
        assert!(c[2].candidate.contains(" typ host") && c[2].candidate.contains(" 9002 "));
        assert_eq!(c[0].sdp_mid.as_deref(), Some("0"));
    }

    #[test]
    fn teredo_matches_original_algorithm() {
        // 2001:0:14c9:d102:3087:f3fd:c139:8787 → ~0xc139 = 0x3ec6, ~0x8787 = 0x7878 → 62.198.120.120,
        // port ~0xf3fd = 0x0c02 = 3074. The public address in the real test was 62.198.120.120.
        assert_eq!(teredo_ipv4("2001:0:14c9:d102:3087:f3fd:c139:8787"), Some(("62.198.120.120".into(), 3074)));
        assert_eq!(teredo_ipv4("2001::14c9:d102:3087:f3fd:c139:8787"), Some(("62.198.120.120".into(), 3074)));
        assert_eq!(teredo_ipv4("fdcb:eb21:6ea6:aa8e:403:6310:b471:b1af"), None);
    }
}

/// H.264 SPS/PPS from `sprop-parameter-sets` in an SDP, as Annex B (start code before each).
pub fn h264_parameter_sets(sdp: &str) -> Vec<u8> {
    use base64::Engine;
    let mut out = Vec::new();
    for line in sdp.lines() {
        let Some(i) = line.find("sprop-parameter-sets=") else { continue };
        let v = line[i + "sprop-parameter-sets=".len()..].split(';').next().unwrap_or("");
        for part in v.split(',') {
            if let Ok(b) = base64::engine::general_purpose::STANDARD.decode(part.trim()) {
                out.extend_from_slice(&[0, 0, 0, 1]);
                out.extend_from_slice(&b);
            }
        }
        if !out.is_empty() {
            break;
        }
    }
    out
}

#[cfg(test)]
mod parameter_set_tests {
    #[test]
    fn reads_sprop() {
        let sdp = "a=fmtp:102 level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e01f;sprop-parameter-sets=Z0LgH5WgFAFuQA==,aM48gA==\r\n";
        let ps = super::h264_parameter_sets(sdp);
        assert_eq!(&ps[..5], &[0, 0, 0, 1, 0x67]);
        assert!(ps.windows(5).any(|w| w == [0, 0, 0, 1, 0x68]));
        assert!(super::h264_parameter_sets("a=fmtp:111 minptime=10").is_empty());
    }
}
