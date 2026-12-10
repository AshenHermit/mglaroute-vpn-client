//! Minimal client TCP state machine over a `Transport`.
//!
//! Only what the MVP needs: three-way handshake, transmit a planned list of
//! segments (each with its own seq/TTL/Timestamp), then read the peer's reply
//! payload. No retransmission, no congestion control — a single round trip plus
//! a read window is enough to observe a ServerHello.

use std::io;
use std::time::Duration;

use crate::packet::{build_ipv4_tcp, parse_ipv4_tcp, TcpOptions, TCP_ACK, TCP_PSH, TCP_SYN};
use crate::strategy::OutSegment;
use crate::transport::Transport;

pub struct TcpClient<'t, T: Transport> {
    t: &'t T,
    snd_nxt: u32,
    rcv_nxt: u32,
    ts_val: u32,
    peer_ts: u32,
    window: u16,
}

impl<'t, T: Transport> TcpClient<'t, T> {
    pub fn new(t: &'t T, isn: u32, ts_val: u32) -> Self {
        TcpClient {
            t,
            snd_nxt: isn,
            rcv_nxt: 0,
            ts_val,
            peer_ts: 0,
            window: 65535,
        }
    }

    /// Send SYN, wait for SYN-ACK, send ACK. Returns once established.
    pub fn connect(&mut self, timeout: Duration) -> io::Result<()> {
        let syn = build_ipv4_tcp(
            self.t.local_ip(),
            self.t.peer().0,
            64,
            true,
            0,
            self.t.local_port(),
            self.t.peer().1,
            self.snd_nxt,
            0,
            TCP_SYN,
            self.window,
            &TcpOptions::none(),
            &[],
        );
        self.t.send(&syn)?;
        // SYN consumes one sequence number.
        self.snd_nxt = self.snd_nxt.wrapping_add(1);

        // Wait for SYN-ACK.
        loop {
            let pkt = match self.t.recv(timeout)? {
                Some(p) => p,
                None => return Err(io::Error::new(io::ErrorKind::TimedOut, "no SYN-ACK")),
            };
            let p = match parse_ipv4_tcp(&pkt) {
                Some(p) => p,
                None => continue,
            };
            if p.flags & (TCP_SYN | TCP_ACK) == (TCP_SYN | TCP_ACK) {
                self.rcv_nxt = p.seq.wrapping_add(1);
                if let Some(ts) = p.ts_val {
                    self.peer_ts = ts;
                }
                break;
            }
        }

        // Send ACK.
        let ack = build_ipv4_tcp(
            self.t.local_ip(),
            self.t.peer().0,
            64,
            true,
            0,
            self.t.local_port(),
            self.t.peer().1,
            self.snd_nxt,
            self.rcv_nxt,
            TCP_ACK,
            self.window,
            &TcpOptions::ts(self.ts_val, self.peer_ts),
            &[],
        );
        self.t.send(&ack)?;
        Ok(())
    }

    /// Send each planned segment verbatim (own seq, TTL, Timestamp) as an
    /// ACK|PSH packet. Advances `snd_nxt` past the highest seq + len of real
    /// segments so a later read can ACK correctly.
    pub fn send_plan(&mut self, segs: &[OutSegment]) -> io::Result<()> {
        let mut max_end = self.snd_nxt;
        for seg in segs {
            let pkt = build_ipv4_tcp(
                self.t.local_ip(),
                self.t.peer().0,
                seg.ttl,
                true,
                seg.ip_id,
                self.t.local_port(),
                self.t.peer().1,
                seg.seq,
                self.rcv_nxt,
                TCP_ACK | TCP_PSH,
                self.window,
                &TcpOptions::ts(seg.ts_val, self.peer_ts),
                &seg.data,
            );
            self.t.send(&pkt)?;
            if !seg.fake {
                let end = seg.seq.wrapping_add(seg.data.len() as u32);
                if end.wrapping_sub(self.snd_nxt) < 0x8000_0000 {
                    max_end = end;
                }
            }
        }
        if max_end.wrapping_sub(self.snd_nxt) < 0x8000_0000 {
            self.snd_nxt = max_end;
        }
        Ok(())
    }

    /// Read up to `want` payload bytes (or until timeout / no more data).
    pub fn read_some(&mut self, want: usize, timeout: Duration) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            if out.len() >= want {
                break;
            }
            let pkt = match self.t.recv(timeout)? {
                Some(p) => p,
                None => break,
            };
            let p = match parse_ipv4_tcp(&pkt) {
                Some(p) => p,
                None => continue,
            };
            let payload = &pkt[p.payload_off..];
            if !payload.is_empty() {
                // Accept regardless of exact seq for the MVP window.
                out.extend_from_slice(payload);
                self.rcv_nxt = self.rcv_nxt.wrapping_add(payload.len() as u32);
                // Acknowledge.
                let ack = build_ipv4_tcp(
                    self.t.local_ip(),
                    self.t.peer().0,
                    64,
                    true,
                    0,
                    self.t.local_port(),
                    self.t.peer().1,
                    self.snd_nxt,
                    self.rcv_nxt,
                    TCP_ACK,
                    self.window,
                    &TcpOptions::ts(self.ts_val, self.peer_ts),
                    &[],
                );
                let _ = self.t.send(&ack);
            }
        }
        Ok(out)
    }
}
