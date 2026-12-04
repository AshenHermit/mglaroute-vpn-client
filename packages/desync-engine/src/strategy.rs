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

use crate::tls::build_client_hello;

/// Forward-declare the sni type via the crate path used by lib re-export.
pub use crate::tls::find_sni;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Strategy {
    /// No transform: the whole ClientHello in one segment.
    None,
    /// zapret2 #429 hostfakesplit.
    HostFakeSplit429 { fake_host: String, ts_offset: i32 },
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
            plan_429(fake_host, *ts_offset, input)
        }
    }
}

fn plan_429(fake_host: &str, ts_offset: i32, input: &PlanInput) -> Vec<OutSegment> {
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
    let fake_hello = build_client_hello(fake_host, [0x5a; 32]);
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
