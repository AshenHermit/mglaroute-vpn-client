use desync_engine::strategy::{plan, PlanInput, Strategy};
use desync_engine::tls::{build_client_hello, find_sni};

fn input_with_sni(hello: &[u8], sni_start: usize, sni_len: usize) -> PlanInput<'_> {
    PlanInput {
        hello,
        sni_start,
        sni_len,
        isn: 1000,
        now_ts: 500,
        real_ttl: 64,
        fake_ttl: 3,
    }
}

#[test]
fn four_eighty_emits_real_hello_and_two_partial_extras() {
    let hello = build_client_hello("example.com", [0x44; 32]);
    let sni = find_sni(&hello).expect("sni");
    let inp = input_with_sni(&hello, sni.start, sni.len);
    let midsld = sni.start + sni.len / 2;
    let segs = plan(&Strategy::TcpSeg480, &inp);

    assert_eq!(segs.len(), 3, "one real hello plus two extra segments");

    let real: Vec<_> = segs.iter().filter(|s| s.data == hello).collect();
    assert_eq!(real.len(), 1, "exactly one full real hello");
    assert_eq!(real[0].seq, 1000);
    assert_eq!(real[0].ip_id, 0, "real segment keeps IP ID 0");

    let pos0 = segs.iter().find(|s| s.seq == 1000 && s.data != hello).expect("pos=0 extra");
    assert_eq!(pos0.data, hello[..midsld]);
    assert!(!pos0.fake);

    let mid = segs.iter().find(|s| s.seq == 1000 + midsld as u32).expect("midsld extra");
    assert_eq!(mid.data, hello[midsld..]);
    assert!(!mid.fake);

    for s in &segs {
        assert_eq!(s.ts_val, 500, "no timestamp shift for 480");
        assert_eq!(s.ttl, 64, "all segments use real TTL");
    }

    let ids: Vec<u16> = segs.iter().map(|s| s.ip_id).collect();
    assert_ne!(pos0.ip_id, 0);
    assert_ne!(mid.ip_id, 0);
    assert_ne!(pos0.ip_id, mid.ip_id, "ip_id=rnd for extras");
    assert_eq!(ids.iter().filter(|&&id| id != 0).count(), 2, "only extras have random IDs");

    let inp_again = input_with_sni(&hello, sni.start, sni.len);
    let ids_again: Vec<u16> = plan(&Strategy::TcpSeg480, &inp_again)
        .iter()
        .map(|s| s.ip_id)
        .collect();
    assert_eq!(ids, ids_again, "same PlanInput must reproduce IP IDs");
}
