use desync_engine::strategy::{plan, PlanInput, Strategy};
use desync_engine::tls::{build_client_hello, find_sni};

fn input<'a>(hello: &'a [u8], sni_start: usize, isn: u32, now: u32) -> PlanInput<'a> {
    PlanInput {
        hello,
        sni_start,
        sni_len: 11, // "example.com"
        isn,
        now_ts: now,
        real_ttl: 64,
        fake_ttl: 3,
    }
}

fn hello() -> Vec<u8> {
    build_client_hello("example.com", [0x44; 32])
}

#[test]
fn none_strategy_is_single_real_segment() {
    let h = hello();
    let sni = find_sni(&h).unwrap();
    let inp = input(&h, sni.start, 1000, 500);
    let segs = plan(&Strategy::None, &inp);
    assert_eq!(segs.len(), 1);
    assert_eq!(segs[0].seq, 1000);
    assert_eq!(segs[0].data, h);
    assert_eq!(segs[0].ts_val, 500);
    assert_eq!(segs[0].ttl, 64);
    assert!(!segs[0].fake);
}

#[test]
fn four_two_nine_real_segments_cover_hello_contiguously() {
    let h = hello();
    let sni = find_sni(&h).unwrap();
    let isn = 1000;
    let inp = input(&h, sni.start, isn, 500);
    let segs = plan(
        &Strategy::HostFakeSplit429 { fake_host: "fake.example".into(), ts_offset: -1000 },
        &inp,
    );

    // Collect real segments, sorted by seq, must reconstruct hello exactly.
    let mut real: Vec<_> = segs.iter().filter(|s| !s.fake).cloned().collect();
    real.sort_by_key(|s| s.seq);
    let mut rebuilt = Vec::new();
    for s in &real {
        assert_eq!(s.seq, isn + rebuilt.len() as u32, "contiguous seq");
        rebuilt.extend_from_slice(&s.data);
    }
    assert_eq!(rebuilt, h, "real segments reconstruct the ClientHello");
}

#[test]
fn four_two_nine_has_one_fake_with_shifted_real_ts() {
    let h = hello();
    let sni = find_sni(&h).unwrap();
    let inp = input(&h, sni.start, 1000, 500);
    let segs = plan(
        &Strategy::HostFakeSplit429 { fake_host: "fake.example".into(), ts_offset: -1000 },
        &inp,
    );

    let fakes: Vec<_> = segs.iter().filter(|s| s.fake).collect();
    assert_eq!(fakes.len(), 1, "nofake2: exactly one fake");
    assert_eq!(fakes[0].seq, 1000 + sni.start as u32, "fake at SNI span seq");
    assert_eq!(fakes[0].ttl, 3, "fake low TTL");

    for s in segs.iter().filter(|s| !s.fake) {
        assert_eq!(s.ts_val, 500u32.wrapping_sub(1000), "real TS shifted by -1000");
        assert_eq!(s.ttl, 64);
    }
}

fn assert_fake_host_format(host: &[u8]) {
    assert_eq!(host.len(), 12, "fake host must be 8 letters plus .com");
    assert!(host[..8].iter().all(u8::is_ascii_lowercase), "8 lowercase letters");
    assert_eq!(&host[8..], b".com");
}

#[test]
fn fake_host_from_strategy_without_explicit_host() {
    let h = hello();
    let sni = find_sni(&h).unwrap();
    let real_host = sni.host(&h).unwrap();
    let inp = input(&h, sni.start, 1000, 500);
    let segs = plan(&Strategy::HostFake429 { ts_offset: -1000 }, &inp);
    let fake = segs.iter().find(|s| s.fake).expect("fake segment");
    let fake_sni = find_sni(&fake.data).expect("fake sni");
    let fake_host = fake_sni.host(&fake.data).unwrap();
    assert_fake_host_format(fake_host);
    assert_ne!(fake_host, real_host);
}

#[test]
fn fake_host_is_reproducible_for_same_input_and_varies_with_time() {
    let h = hello();
    let sni = find_sni(&h).unwrap();
    let a = input(&h, sni.start, 1000, 500);
    let b = input(&h, sni.start, 1000, 500);
    let c = input(&h, sni.start, 1000, 501);

    let host = |inp: &PlanInput| {
        let segs = plan(&Strategy::HostFake429 { ts_offset: -1000 }, inp);
        let fake = segs.iter().find(|s| s.fake).unwrap();
        let sni = find_sni(&fake.data).unwrap();
        sni.host(&fake.data).unwrap().to_vec()
    };

    assert_eq!(host(&a), host(&b), "same SNI + now_ts must repeat");
    assert_ne!(host(&a), host(&c), "different now_ts must change fake host");
    assert_fake_host_format(&host(&a));
}

#[test]
fn four_two_nine_disorders_after_sni() {
    let h = hello();
    let sni = find_sni(&h).unwrap();
    let inp = input(&h, sni.start, 1000, 500);
    let segs = plan(
        &Strategy::HostFakeSplit429 { fake_host: "fake.example".into(), ts_offset: -1000 },
        &inp,
    );
    // First real segment is the pre-SNI part A (seq == isn).
    assert_eq!(segs[0].seq, 1000);
    assert!(!segs[0].fake);
    // The last real segment carries the SNI span B (starts at isn+sni.start),
    // i.e. B is sent after the post-SNI part C.
    let last_real = segs.iter().rev().find(|s| !s.fake).unwrap();
    assert_eq!(last_real.seq, 1000 + sni.start as u32);
}
