//! TLS ClientHello inspection: detect the record and extract the SNI.
//!
//! Only what the desync layer needs: is this a TLS ClientHello, where does the
//! SNI sit, and do we want to split around it. Parsing is bounds-checked on
//! every read so a malformed/short buffer returns `None` instead of panicking.

/// The parsed location of the SNI host name inside a ClientHello buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sni {
    /// Byte offset of the first host-name byte.
    pub start: usize,
    /// Length of the host name in bytes.
    pub len: usize,
}

impl Sni {
    /// The host name as a lossy UTF-8 string (SNI is ASCII in practice).
    pub fn host<'a>(&self, buf: &'a [u8]) -> Option<&'a [u8]> {
        buf.get(self.start..self.start + self.len)
    }
}

/// True if `data` begins with a TLS handshake record carrying a ClientHello.
///
/// Record: content type `0x16` (handshake), version `0x03 0x0X`, length.
/// Handshake: type `0x01` (client_hello).
pub fn is_tls_client_hello(data: &[u8]) -> bool {
    data.len() >= 6 && data[0] == 0x16 && data[5] == 0x01
}

fn be16(data: &[u8], off: usize) -> Option<usize> {
    let hi = *data.get(off)? as usize;
    let lo = *data.get(off + 1)? as usize;
    Some((hi << 8) | lo)
}

/// Walk the ClientHello structure and return the SNI host name position.
///
/// Layout (RFC 8446 / 5246):
/// `[record hdr 5][handshake hdr 4][legacy_version 2][random 32]`
/// `[session_id_len 1 + session_id][cipher_suites_len 2 + suites]`
/// `[compression_len 1 + methods][extensions_len 2 + extensions]`
/// each extension `[type 2][len 2][body]`, SNI = type `0x0000`,
/// body `[list_len 2][type 1][name_len 2][name]`.
pub fn find_sni(data: &[u8]) -> Option<Sni> {
    if !is_tls_client_hello(data) {
        return None;
    }
    // Skip record header (5) + handshake header (4) + version (2) + random (32).
    let mut off = 5 + 4 + 2 + 32;

    let session_id_len = *data.get(off)? as usize;
    off = off.checked_add(1 + session_id_len)?;

    let cipher_len = be16(data, off)?;
    off = off.checked_add(2 + cipher_len)?;

    let compression_len = *data.get(off)? as usize;
    off = off.checked_add(1 + compression_len)?;

    let ext_total = be16(data, off)?;
    off = off.checked_add(2)?;
    let ext_end = off.checked_add(ext_total)?.min(data.len());

    while off + 4 <= ext_end {
        let ext_type = be16(data, off)?;
        let ext_len = be16(data, off + 2)?;
        let body = off + 4;
        if ext_type == 0x0000 {
            // server_name extension body (`body`): list_len(2), entry:
            // name_type(1), name_len(2), name.
            let name_type = *data.get(body + 2)?;
            let name_len = be16(data, body + 3)?;
            let host_start = body.checked_add(5)?;
            if name_type != 0 || name_len == 0 || host_start + name_len > data.len() {
                return None;
            }
            return Some(Sni {
                start: host_start,
                len: name_len,
            });
        }
        off = body.checked_add(ext_len)?;
    }
    None
}

/// Test-only helpers shared with other modules' tests.
#[cfg(test)]
pub(crate) mod tests_support {
    /// Build a minimal TLS ClientHello record carrying a host_name SNI.
    pub fn client_hello(host: &str, pad_exts: usize) -> Vec<u8> {
        let mut exts = Vec::new();
        let mut sni_body = Vec::new();
        sni_body.extend_from_slice(&((host.len() + 3) as u16).to_be_bytes());
        sni_body.push(0);
        sni_body.extend_from_slice(&(host.len() as u16).to_be_bytes());
        sni_body.extend_from_slice(host.as_bytes());
        exts.extend_from_slice(&0u16.to_be_bytes());
        exts.extend_from_slice(&(sni_body.len() as u16).to_be_bytes());
        exts.extend_from_slice(&sni_body);
        for _ in 0..pad_exts {
            exts.extend_from_slice(&0x002bu16.to_be_bytes());
            exts.extend_from_slice(&2u16.to_be_bytes());
            exts.extend_from_slice(&[0x03, 0x04]);
        }
        let mut body = Vec::new();
        body.extend_from_slice(&[0x03, 0x03]);
        body.extend_from_slice(&[0x11; 32]);
        body.push(0);
        body.extend_from_slice(&[0x00, 0x02, 0x13, 0x01]);
        body.extend_from_slice(&[0x01, 0x00]);
        body.extend_from_slice(&(exts.len() as u16).to_be_bytes());
        body.extend_from_slice(&exts);
        let mut hs = Vec::new();
        hs.push(0x01);
        let len = body.len() as u32;
        hs.extend_from_slice(&len.to_be_bytes()[1..]);
        hs.extend_from_slice(&body);
        let mut rec = Vec::new();
        rec.push(0x16);
        rec.extend_from_slice(&[0x03, 0x01]);
        rec.extend_from_slice(&(hs.len() as u16).to_be_bytes());
        rec.extend_from_slice(&hs);
        rec
    }
}

#[cfg(test)]
mod tests {
    use super::tests_support::client_hello;
    use super::*;

    #[test]
    fn detects_client_hello() {
        let hello = client_hello("example.com", 0);
        assert!(is_tls_client_hello(&hello));
        assert!(!is_tls_client_hello(b"GET / HTTP/1.1\r\n"));
        assert!(!is_tls_client_hello(&[0x16, 0x03, 0x01, 0x00, 0x00]));
    }

    #[test]
    fn extracts_sni() {
        let hello = client_hello("blocked.example.org", 3);
        let sni = find_sni(&hello).expect("sni");
        assert_eq!(sni.host(&hello).unwrap(), b"blocked.example.org");
    }

    #[test]
    fn sni_offset_matches_bytes() {
        let hello = client_hello("a.bc", 0);
        let sni = find_sni(&hello).unwrap();
        assert_eq!(&hello[sni.start..sni.start + sni.len], b"a.bc");
    }

    #[test]
    fn returns_none_without_extensions() {
        // Content type + handshake type match but body too short.
        let data = [0x16, 0x03, 0x01, 0x00, 0x30, 0x01, 0x03, 0x03];
        assert!(find_sni(&data).is_none());
    }

    #[test]
    fn returns_none_on_truncated_buffer() {
        let mut hello = client_hello("truncation.test", 0);
        hello.truncate(hello.len() - 4);
        // Must not panic; may or may not find the SNI depending on where cut lands.
        let _ = find_sni(&hello);
    }
}
