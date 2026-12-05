//! Fragmentation strategies for the first outbound payload (TLS ClientHello).
//!
//! Each strategy decides how to chop a single payload into writes and in what
//! order. A small inter-segment delay gives the kernel time to emit separate
//! TCP segments before Nagle could coalesce them (pair with `TCP_NODELAY`).

use std::time::Duration;

/// How to fragment the first payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Strategy {
    /// Send nothing special; one write.
    None,
    /// Split at `at` bytes: `[..at] [at..]`.
    Split { at: usize },
    /// Split at `at` bytes, send the tail first: `[at..] [..at]`.
    SplitReverse { at: usize },
    /// Split into `count` equal chunks in order.
    Disorder { count: usize },
    /// Split into `count` equal chunks, last chunk first.
    DisorderReverse { count: usize },
}

/// One planned write: an offset and a length into the payload buffer.
pub type Chunk = (usize, usize);

impl Strategy {
    /// Compute the ordered list of `(offset, len)` writes for `len` bytes.
    ///
    /// Guarantees every returned chunk is non-empty and within `0..len`, and
    /// that concatenating them in *buffer order* reproduces the whole payload.
    pub fn plan(&self, len: usize) -> Vec<Chunk> {
        if len == 0 {
            return Vec::new();
        }
        match *self {
            Strategy::None => vec![(0, len)],
            Strategy::Split { at } => {
                let at = at.clamp(1, len.saturating_sub(1).max(1));
                if at >= len {
                    vec![(0, len)]
                } else {
                    vec![(0, at), (at, len - at)]
                }
            }
            Strategy::SplitReverse { at } => {
                let at = at.clamp(1, len.saturating_sub(1).max(1));
                if at >= len {
                    vec![(0, len)]
                } else {
                    vec![(at, len - at), (0, at)]
                }
            }
            Strategy::Disorder { count } => chunks(len, count, false),
            Strategy::DisorderReverse { count } => chunks(len, count, true),
        }
    }
}

/// Split `len` into `count` chunks; optionally emit them in reverse order.
fn chunks(len: usize, count: usize, reverse: bool) -> Vec<Chunk> {
    let count = count.clamp(2, 20);
    let size = (len / count).max(1);
    let mut out = Vec::new();
    let mut off = 0;
    while off < len {
        let l = size.min(len - off);
        out.push((off, l));
        off += l;
    }
    if reverse {
        out.reverse();
    }
    out
}

/// A complete desync plan: writes plus the pause between them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub chunks: Vec<Chunk>,
    pub delay: Duration,
}

impl Plan {
    pub fn new(strategy: Strategy, len: usize, delay: Duration) -> Self {
        Self {
            chunks: strategy.plan(len),
            delay,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ordered(buf: usize, strategy: &Strategy) -> Vec<u8> {
        let mut out = vec![0u8; buf];
        for (o, l) in strategy.plan(buf) {
            for b in &mut out[o..o + l] {
                *b = o as u8;
            }
        }
        out
    }

    #[test]
    fn split_is_two_nonempty_parts() {
        let p = Strategy::Split { at: 2 }.plan(10);
        assert_eq!(p, vec![(0, 2), (2, 8)]);
    }

    #[test]
    fn split_reverse_swaps_order() {
        let p = Strategy::SplitReverse { at: 3 }.plan(10);
        assert_eq!(p, vec![(3, 7), (0, 3)]);
    }

    #[test]
    fn split_clamps_too_big() {
        // 999 clamps to len-1, producing a valid two-part split.
        let p = Strategy::Split { at: 999 }.plan(4);
        assert_eq!(p, vec![(0, 3), (3, 1)]);
    }

    #[test]
    fn split_single_byte_sends_whole() {
        let p = Strategy::Split { at: 2 }.plan(1);
        assert_eq!(p, vec![(0, 1)]);
    }

    #[test]
    fn split_at_zero_clamps_to_one() {
        let p = Strategy::Split { at: 0 }.plan(4);
        assert_eq!(p, vec![(0, 1), (1, 3)]);
    }

    #[test]
    fn disorder_covers_whole_buffer() {
        let p = Strategy::Disorder { count: 3 }.plan(10);
        let total: usize = p.iter().map(|(_, l)| *l).sum();
        assert_eq!(total, 10);
        assert!(p.iter().all(|(_, l)| *l > 0));
        // Buffer order (sorted by offset) tiles the buffer contiguously.
        let mut sorted = p.clone();
        sorted.sort();
        let mut next = 0usize;
        for (o, l) in sorted {
            assert_eq!(o, next);
            next += l;
        }
        assert_eq!(next, 10);
    }

    #[test]
    fn disorder_reverse_is_reversed() {
        let fwd = Strategy::Disorder { count: 3 }.plan(10);
        let rev = Strategy::DisorderReverse { count: 3 }.plan(10);
        let mut fwd_rev = fwd.clone();
        fwd_rev.reverse();
        assert_eq!(rev, fwd_rev);
    }

    #[test]
    fn empty_payload_yields_no_chunks() {
        assert!(Strategy::Split { at: 5 }.plan(0).is_empty());
        assert!(Strategy::None.plan(0).is_empty());
    }

    #[test]
    fn ordering_reproduces_buffer() {
        for s in [
            Strategy::Split { at: 2 },
            Strategy::SplitReverse { at: 2 },
            Strategy::Disorder { count: 4 },
            Strategy::DisorderReverse { count: 4 },
        ] {
            let buf: Vec<u8> = (0..16).map(|i| i as u8).collect();
            let mut restored = vec![0u8; 16];
            for (o, l) in s.plan(16) {
                restored[o..o + l].copy_from_slice(&buf[o..o + l]);
            }
            assert_eq!(restored, buf, "strategy {s:?}");
        }
        let _ = ordered(8, &Strategy::None);
    }
}
