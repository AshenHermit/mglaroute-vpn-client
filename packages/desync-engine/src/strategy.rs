//! Desync strategies expressed as an ordered list of output segments.
//!
//! The MVP implements zapret2 strategy #429:
//! `hostfakesplit:disorder_after:nofake2:tcp_ts=-1000:repeats=1`.
//!
//! Mapping:
//! - `tcp_ts=-1000`: real segments carry `now − 1000` in their TCP Timestamp.
//! - `hostfakesplit`: split the ClientHello around the SNI host (A | B | C) and
//!   emit one fake TLS record carrying a random host as a separate low-TTL
//!   segment placed at the SNI span's sequence.
//! - `disorder_after`: send `[A, fake, C, B]` — the post-SNI part goes out
//!   before the SNI span.
//! - `nofake2`: only one fake insert.
//!
//! Catalog provenance (Igareck anti-dpi-for-russia,
//! <https://github.com/igareck/anti-dpi-for-russia>):
//! `Number: 429`,
//! `RecipeSHA256: 1beba738ae11acdaf1f7034f21ab2b98f76e19cb87e264ba546cc0e69bdf50e7`.

use crate::tls::build_client_hello;

/// Forward-declare the sni type via the crate path used by lib re-export.
pub use crate::tls::find_sni;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Strategy {
    /// No transform: the whole ClientHello in one segment.
    None,
    /// zapret2 #429 hostfakesplit with a caller-supplied fake host.
    HostFakeSplit429 { fake_host: String, ts_offset: i32 },
    /// zapret2 #429 with a reproducible fake host derived from SNI + `now_ts`.
    HostFake429 { ts_offset: i32 },
}

/// One thing to transmit. Sequence numbers are absolute (from the payload
/// stream's ISN); segments are emitted in list order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutSegment {
    pub seq: u32,
    pub ttl: u8,
    pub ts_val: u32,
    pub data: Vec<u8>,
    pub fake: bool,
}

pub struct PlanInput<'a> {
    pub hello: &'a [u8],
    pub sni_start: usize,
    pub sni_len: usize,
    pub isn: u32,
    pub now_ts: u32,
    pub real_ttl: u8,
    pub fake_ttl: u8,
}

/// Build the ordered output segments for the first payload (ClientHello).
pub fn plan(strategy: &Strategy, input: &PlanInput) -> Vec<OutSegment> {
    match strategy {
        Strategy::None => vec![OutSegment {
            seq: input.isn,
            ttl: input.real_ttl,
            ts_val: input.now_ts,
            data: input.hello.to_vec(),
            fake: false,
        }],
        Strategy::HostFakeSplit429 { fake_host, ts_offset } => {
            plan_429(Some(fake_host), *ts_offset, input)
        }
        Strategy::HostFake429 { ts_offset } => plan_429(None, *ts_offset, input),
    }
}

/// Deterministic fake host: 8 lowercase letters plus `.com`. Seeded from the
/// real SNI and `now_ts` with a local xorshift so `strategy` stays independent
/// of `engine`. Not cryptographic; only a distinct, reproducible DPI decoy.
fn deterministic_fake_host(sni: &str, now_ts: u32) -> String {
    let mut x = 0x811c9dc5u32; // FNV-1a offset basis
    for b in sni.bytes() {
        x ^= b as u32;
        x = x.wrapping_mul(0x01000193);
    }
    x ^= now_ts;
    if x == 0 {
        x = 0x9e3779b9;
    }
    let mut host = String::with_capacity(12);
    for _ in 0..8 {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        host.push((b'a' + (x % 26) as u8) as char);
    }
    host.push_str(".com");
    host
}

fn plan_429(fake_host: Option<&str>, ts_offset: i32, input: &PlanInput) -> Vec<OutSegment> {
    let h = input.hello;
    let s = input.sni_start.min(h.len());
    let e = (input.sni_start + input.sni_len).min(h.len());

    let part_a = h[..s].to_vec();
    let part_b = h[s..e].to_vec();
    let part_c = h[e..].to_vec();

    // tcp_ts = now + offset (offset is negative for -1000); wrapping math.
    let real_ts = input.now_ts.wrapping_add(ts_offset as u32);

    let seg_a = OutSegment {
        seq: input.isn,
        ttl: input.real_ttl,
        ts_val: real_ts,
        data: part_a,
        fake: false,
    };
    let seg_b = OutSegment {
        seq: input.isn.wrapping_add(s as u32),
        ttl: input.real_ttl,
        ts_val: real_ts,
        data: part_b,
        fake: false,
    };
    let seg_c = OutSegment {
        seq: input.isn.wrapping_add(e as u32),
        ttl: input.real_ttl,
        ts_val: real_ts,
        data: part_c,
        fake: false,
    };

    // Fake ClientHello with a random host, stamped with the current (unshifted)
    // Timestamp and a low TTL so DPI accepts it but the server drops it.
    let host = match fake_host {
        Some(h) => h.to_string(),
        None => {
            let real_sni = find_sni(input.hello)
                .and_then(|s| s.host(input.hello))
                .map(|b| String::from_utf8_lossy(b).into_owned())
                .unwrap_or_default();
            deterministic_fake_host(&real_sni, input.now_ts)
        }
    };
    let fake_hello = build_client_hello(&host, [0x5a; 32]);
    let fake_seg = OutSegment {
        seq: input.isn.wrapping_add(s as u32),
        ttl: input.fake_ttl,
        ts_val: input.now_ts,
        data: fake_hello,
        fake: true,
    };

    // disorder_after: [A, fake, C, B].
    vec![seg_a, fake_seg, seg_c, seg_b]
}
