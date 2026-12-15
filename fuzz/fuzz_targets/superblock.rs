//! Суперблок контейнера: довільні байти в розбір. Жодної паніки; розібране кодується в ті самі
//! байти (формат канонічний), а екстенти — у межах смуги, без перекриттів і без якорів.
#![no_main]

use kg_crypto::{BLOCK_PAYLOAD_LEN, Lane, MIN_GROUPS, Superblock, anchors};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: (u16, u8, &[u8])| {
    let (tier, mk_byte, bytes) = input;
    let mut payload = [0u8; BLOCK_PAYLOAD_LEN];
    let n = bytes.len().min(BLOCK_PAYLOAD_LEN);
    payload[..n].copy_from_slice(&bytes[..n]);
    // Смуга — з самого суперблока, щоб розбір ішов далі за перший байт.
    let Some(lane) = Lane::new(payload[1] % Lane::COUNT) else {
        return;
    };
    // Усі розміри до MAX_GROUPS: межі смуги 0 на 2^27 блоків теж.
    let groups = MIN_GROUPS * (1 + u32::from(tier % 1024));
    let Ok(anchors) = anchors(&[mk_byte; 32], lane) else {
        return;
    };
    let Ok(sb) = Superblock::parse(&payload, lane, groups, &anchors) else {
        return;
    };
    let capacity = lane.blocks(sb.groups);
    let mut spans: Vec<(u64, u64)> = Vec::new();
    for e in sb.objects.iter().flat_map(|o| &o.extents) {
        let (start, end) = (u64::from(e.start), u64::from(e.start) + u64::from(e.len));
        assert!(e.len > 0 && end <= capacity && !anchors.within(e.start, e.len));
        spans.push((start, end));
    }
    spans.sort_unstable();
    assert!(spans.windows(2).all(|w| w[0].1 <= w[1].0));
    let mut again = [0xaau8; BLOCK_PAYLOAD_LEN];
    sb.encode(groups, &anchors, &mut again).unwrap();
    assert_eq!(again, payload);
});
