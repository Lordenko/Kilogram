#![allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation
)]

// Вектори — з еталона на Python (`hmac`, `hashlib` і libsodium
// `crypto_aead_xchacha20poly1305_ietf_encrypt` через ctypes), незалежного від цього коду.

use sha2::{Digest, Sha256};

use super::*;
use crate::testutil::{BrokenEntropy, FixedEntropy, hex};

fn seq<const N: usize>(start: u8) -> [u8; N] {
    core::array::from_fn(|i| start.wrapping_add(i as u8))
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn perm(seed: &[u8; KEY_LEN], group: u32) -> [u8; GROUP_BLOCKS] {
    let mut out = [[0u8; GROUP_BLOCKS]];
    lane_permutations(seed, group, &mut out).unwrap();
    out[0]
}

fn lane(k: u8) -> Lane {
    Lane::new(k).unwrap()
}

fn physical(seed: &[u8; KEY_LEN], lane: Lane, i: u32) -> u64 {
    let (group, rank) = lane_locate(lane, i).unwrap();
    block_number(group, perm(seed, group)[usize::from(rank)])
}

#[test]
fn format_is_frozen() {
    assert_eq!(label::CONT_LANES, b"kg/cont-lanes/v1");
    assert_eq!(label::CONT_ANCHOR, b"kg/cont-anchor/v1");
    assert_eq!(label::CONT_BLOCK, b"kg/cont-block/v1");
    assert_eq!(
        (BLOCK_LEN, BLOCK_PAYLOAD_LEN, PAYLOAD_START),
        (4136, 4096, 24)
    );
    assert_eq!((GROUP_BLOCKS, GROUP_LEN), (256, 1_058_816));
    assert_eq!(
        (GROUPS_PER_GIB, MIN_GROUPS, MAX_GROUPS),
        (1024, 1024, 1 << 20)
    );
    assert_eq!((SB_MAX_OBJECTS, SB_MAX_EXTENTS), (32, 408));
    assert_eq!(
        (
            object_kind::DATABASE,
            object_kind::WAL,
            object_kind::DOUBLEWRITE
        ),
        (1, 2, 3)
    );
    let classes = [
        BlockClass::Data,
        BlockClass::Superblock,
        BlockClass::Keyring,
    ];
    assert_eq!(classes.map(BlockClass::code), [1, 2, 3]);
    let layout: Vec<_> = (0..Lane::COUNT)
        .map(|k| (lane(k).per_group(), lane(k).first_rank()))
        .collect();
    assert_eq!(
        layout,
        [
            (128, 0),
            (64, 128),
            (32, 192),
            (16, 224),
            (8, 240),
            (4, 248),
            (2, 252),
            (1, 254),
            (1, 255)
        ]
    );
    assert!(Lane::new(9).is_none());
}

#[test]
fn lanes_follow_slot_regions() {
    for slot in SlotIndex::all() {
        let expected = slot.get().saturating_sub(7);
        assert_eq!(Lane::of_slot(slot).get(), expected);
    }
    assert_eq!(format!("{:?}", lane(8)), "Lane(..)");
}

#[test]
fn ranks_cover_every_lane_exactly() {
    let mut counts = [0u32; 9];
    for r in 0..=u8::MAX {
        counts[usize::from(lane_of_rank(r).get())] += 1;
    }
    let expected: Vec<u32> = (0..9).map(|k| lane(k).per_group()).collect();
    assert_eq!(counts.to_vec(), expected);
}

#[test]
fn container_sizes_are_whole_gib() {
    let tiers = [
        (1024, 1_084_227_584u64),
        (2048, 2_168_455_168),
        (4096, 4_336_910_336),
        (8192, 8_673_820_672),
        (16384, 17_347_641_344),
        (32768, 34_695_282_688),
    ];
    for (groups, len) in tiers {
        assert_eq!(container_len(groups), Ok(len));
        assert_eq!(container_groups(len), Ok(groups));
    }
    for bad in [0, 1023, 1025, 3000, MAX_GROUPS + 1024, u32::MAX] {
        assert_eq!(container_len(bad), Err(CryptoError::Malformed));
    }
    assert!(container_len(MAX_GROUPS).is_ok());
    for bad in [
        0,
        GROUP_LEN,
        1_084_227_584 + 1,
        1_084_227_584 - GROUP_LEN,
        u64::MAX,
    ] {
        assert_eq!(container_groups(bad), Err(CryptoError::Malformed));
    }
    assert_eq!(lane(0).blocks(1024), 131_072);
    assert_eq!(lane(8).blocks(32768), 32_768);
}

#[test]
fn permutations_match_the_reference() {
    let seed = seq::<32>(0x20);
    let pi0 = perm(&seed, 0);
    assert_eq!(&pi0[..4], hex("594f75c3").as_slice());
    assert_eq!(pi0[255], 0xb3);
    assert_eq!(
        sha(&pi0),
        "0850f6763e103c7ab1d874e0a7e570c51e0cd8d5ad15543d83167d699c1c656e"
    );
    assert_eq!(
        sha(&perm(&seed, 1)),
        "82c0d647dc1ae4c6073865e8af0f4050ccf486e226887e7b8075cda948d65b90"
    );
    assert_eq!(
        sha(&perm(&seed, MAX_GROUPS - 1)),
        "6dfcab4c7b3a4fd9016904bf1c9bb93a9f44c8e3e5dc466806e1b8c92f29cb8f"
    );
    let mut batch = [[0u8; GROUP_BLOCKS]; 2];
    lane_permutations(&seed, 0, &mut batch).unwrap();
    assert_eq!(batch, [pi0, perm(&seed, 1)]);
}

#[test]
fn lane_blocks_match_the_reference() {
    let seed = seq::<32>(0x20);
    let main: Vec<u64> = (0..4).map(|i| physical(&seed, lane(0), i)).collect();
    assert_eq!(main, [89, 79, 117, 195]);
    let deepest: Vec<u64> = (0..3).map(|i| physical(&seed, lane(8), i)).collect();
    assert_eq!(deepest, [179, 408, 567]);
}

#[test]
fn permutations_are_bijections_with_an_inverse() {
    let seed = seq::<32>(0x20);
    let mut perms = vec![[0u8; GROUP_BLOCKS]; 64];
    lane_permutations(&seed, 0, &mut perms).unwrap();
    for (g, p) in perms.iter().enumerate() {
        let mut seen = [false; 256];
        p.iter().for_each(|x| seen[usize::from(*x)] = true);
        assert!(seen.iter().all(|s| *s));
        for pos in 0..=u8::MAX {
            let (l, i) = lane_of_block(p, g as u32, pos).unwrap();
            let (group, rank) = lane_locate(l, i).unwrap();
            assert_eq!((group, p[usize::from(rank)]), (g as u32, pos));
        }
    }
    let mut not_perm = [0u8; GROUP_BLOCKS];
    not_perm[1] = 1;
    assert_eq!(lane_of_block(&not_perm, 0, 7), Err(CryptoError::Malformed));
}

#[test]
fn permutations_look_uniform() {
    // χ² позиції рангу 0 на 16 384 групах; поріг — χ²(0,999) з 255 ступенями свободи.
    let seed = seq::<32>(0x20);
    let mut perms = vec![[0u8; GROUP_BLOCKS]; 16_384];
    lane_permutations(&seed, 0, &mut perms).unwrap();
    for rank in [0, 255] {
        let mut counts = [0f64; 256];
        perms
            .iter()
            .for_each(|p| counts[usize::from(p[rank])] += 1.0);
        let expected = perms.len() as f64 / 256.0;
        let chi2: f64 = counts
            .iter()
            .map(|c| (c - expected).powi(2) / expected)
            .sum();
        assert!(chi2 < 330.6, "rank {rank}: chi2 {chi2}");
    }
}

#[test]
fn groups_past_the_limit_are_refused() {
    let seed = seq::<32>(0x20);
    let mut out = [[7u8; GROUP_BLOCKS]; 2];
    assert_eq!(
        lane_permutations(&seed, MAX_GROUPS - 1, &mut out),
        Err(CryptoError::TooLarge)
    );
    assert_eq!(out, [[0u8; GROUP_BLOCKS]; 2]);
    assert_eq!(lane_locate(lane(8), MAX_GROUPS), Err(CryptoError::TooLarge));
    assert!(lane_locate(lane(8), MAX_GROUPS - 1).is_ok());
    assert_eq!(
        lane_of_block(&perm(&seed, 0), MAX_GROUPS, 0),
        Err(CryptoError::TooLarge)
    );
    assert_eq!(block_number(MAX_GROUPS - 1, 255), (1 << 28) - 1);
}

#[test]
fn anchors_match_the_reference() {
    let mk = seq::<32>(0x40);
    let cases = [
        (0, [92982, 30576, 70962, 8921]),
        (1, [37481, 46214, 31753, 51409]),
        (7, [798, 456, 493, 934]),
        (8, [865, 783, 632, 77]),
    ];
    for (k, expected) in cases {
        let a = anchors(&mk, lane(k)).unwrap();
        assert_eq!(a.all(), expected);
        assert_eq!(
            [
                a.superblock(AnchorCopy::A),
                a.superblock(AnchorCopy::B),
                a.keyring(AnchorCopy::A),
                a.keyring(AnchorCopy::B)
            ],
            expected
        );
    }
    assert_eq!(
        format!("{:?}", anchors(&mk, lane(0)).unwrap()),
        "Anchors(..)"
    );
}

#[test]
fn anchors_skip_repeated_draws() {
    // Витяги 832, 708, 613, 613, 355: повтор пропускається.
    let mk: [u8; 32] = core::array::from_fn(|i| if i % 2 == 0 { 0x0d } else { 0 });
    assert_eq!(anchors(&mk, lane(8)).unwrap().all(), [832, 708, 613, 355]);
}

#[test]
fn anchors_stay_in_the_smallest_container() {
    for k in 0..Lane::COUNT {
        for b in 0..32u8 {
            let a = anchors(&[b; 32], lane(k)).unwrap().all();
            let limit = lane(k).per_group() * MIN_GROUPS;
            assert!(a.iter().all(|x| *x < limit));
            let mut sorted = a;
            sorted.sort_unstable();
            assert!(sorted.windows(2).all(|w| w[0] != w[1]));
        }
    }
}

/// Байти в keyring резервного профілю заморожено: за ними примус знаходить, що стирати.
#[test]
fn anchor_record_is_canonical() {
    let lane = Lane::MAIN;
    let a = anchors(&[7; KEY_LEN], lane).unwrap();
    let bytes = a.encode();
    for (chunk, index) in bytes.chunks(4).zip(a.all()) {
        assert_eq!(chunk, index.to_le_bytes());
    }
    assert_eq!(bytes[16..], [0; 16]);
    assert!(Anchors::decode(&bytes, lane).is_ok_and(|b| b == a));
    let n = lane.per_group() * MIN_GROUPS;
    let mut far = bytes;
    far[..4].copy_from_slice(&n.to_le_bytes());
    let mut twice = bytes;
    twice.copy_within(..4, 12);
    let mut tail = bytes;
    tail[31] = 1;
    for bad in [far, twice, tail] {
        assert_eq!(
            Anchors::decode(&bad, lane).err(),
            Some(CryptoError::Malformed)
        );
    }
}

#[test]
fn anchors_within_checks_ranges() {
    let a = anchors(&seq::<32>(0x40), lane(7)).unwrap(); // [798, 456, 493, 934]
    assert!(a.within(456, 1));
    assert!(a.within(400, 57));
    assert!(!a.within(400, 56));
    assert!(!a.within(457, 36));
    assert!(a.within(0, u32::MAX));
}

fn block_keys(mk: &[u8; KEY_LEN]) -> Vec<String> {
    [
        BlockClass::Data,
        BlockClass::Superblock,
        BlockClass::Keyring,
    ]
    .into_iter()
    .map(|class| {
        let mut key = [0u8; KEY_LEN];
        block_key(mk, class, &mut key).unwrap();
        key.iter().map(|b| format!("{b:02x}")).collect()
    })
    .collect()
}

#[test]
fn block_keys_match_the_reference() {
    assert_eq!(
        block_keys(&seq::<32>(0x40)),
        [
            "2ff3cadbe8a793286b25bcad4dbfb96a9a3194244ccf09fb9f1c0b368ee85850",
            "0e08dd195ab0833c63a516687a1b03cbd8dd6816e9c35c10c543bd742772dcb4",
            "515f57a393d38d005d12294a90249ebfc87e3da3298e0ba5b978c2f221170cb6",
        ]
    );
}

fn sealed(
    class: BlockClass,
    number: u64,
    payload: &[u8; BLOCK_PAYLOAD_LEN],
) -> Box<[u8; BLOCK_LEN]> {
    let mut block = Box::new([0u8; BLOCK_LEN]);
    block[PAYLOAD_START..PAYLOAD_START + BLOCK_PAYLOAD_LEN].copy_from_slice(payload);
    let blocks = core::slice::from_mut(&mut *block);
    let mut rng = FixedEntropy::new(&seq::<24>(0x80));
    seal_blocks(&seq::<32>(0x40), class, &[number], blocks, &mut rng).unwrap();
    block
}

#[test]
fn blocks_match_the_reference() {
    let zero = sealed(BlockClass::Data, 0, &[0u8; BLOCK_PAYLOAD_LEN]);
    assert_eq!(
        sha(&*zero),
        "1599718f1bfe599e6b9e6139f8fedb4951a1587e313964051e9774027de88917"
    );
    assert_eq!(
        &zero[BLOCK_LEN - 16..],
        hex("e5104f2ea3ed3ace172824cb094f5915").as_slice()
    );
    assert_eq!(&zero[..24], seq::<24>(0x80).as_slice());
    let counting: [u8; BLOCK_PAYLOAD_LEN] = core::array::from_fn(|i| i as u8);
    assert_eq!(
        sha(&*sealed(BlockClass::Superblock, (1 << 40) + 5, &counting)),
        "fd4586c57ab910a68e40f08fda0ca8bf80380273ed4ae623906f9394b482ebdd"
    );
}

#[test]
fn blocks_round_trip_in_batches() {
    let mk = seq::<32>(0x40);
    let numbers = [3u64, 9, 1 << 27];
    let mut blocks = vec![[0u8; BLOCK_LEN]; 3];
    for (n, block) in blocks.iter_mut().enumerate() {
        block[PAYLOAD_START..PAYLOAD_START + BLOCK_PAYLOAD_LEN].fill(n as u8 + 1);
    }
    let plain = blocks.clone();
    let mut rng = FixedEntropy::new(&seq::<64>(0));
    seal_blocks(&mk, BlockClass::Data, &numbers, &mut blocks, &mut rng).unwrap();
    assert_ne!(blocks, plain);
    open_blocks(&mk, BlockClass::Data, &numbers, &mut blocks).unwrap();
    for (got, want) in blocks.iter().zip(&plain) {
        assert_eq!(
            got[PAYLOAD_START..PAYLOAD_START + BLOCK_PAYLOAD_LEN],
            want[PAYLOAD_START..PAYLOAD_START + BLOCK_PAYLOAD_LEN]
        );
    }
}

/// Відкриття, що має впасти, — і буфери після нього нулі.
fn refused(mk: &[u8; KEY_LEN], class: BlockClass, number: u64, block: &[u8; BLOCK_LEN]) {
    let mut blocks = vec![*block, *block];
    let numbers = [number, number];
    assert_eq!(
        open_blocks(mk, class, &numbers, &mut blocks),
        Err(CryptoError::Unauthentic)
    );
    assert!(blocks.iter().all(|b| b.iter().all(|x| *x == 0)));
}

#[test]
fn blocks_refuse_anything_else() {
    let mk = seq::<32>(0x40);
    let block = sealed(BlockClass::Data, 77, &[0x5a; BLOCK_PAYLOAD_LEN]);
    let mut ok = vec![*block];
    open_blocks(&mk, BlockClass::Data, &[77], &mut ok).unwrap();
    for at in [0, 23, 24, 2000, 4119, 4120, 4135] {
        let mut changed = *block;
        changed[at] ^= 1;
        refused(&mk, BlockClass::Data, 77, &changed);
    }
    refused(&mk, BlockClass::Superblock, 77, &block);
    refused(&mk, BlockClass::Data, 78, &block);
    refused(&mk, BlockClass::Data, 77 | (1 << 40), &block);
    refused(&seq::<32>(0x41), BlockClass::Data, 77, &block);
    let random: [u8; BLOCK_LEN] = core::array::from_fn(|i| (i * 31 + 7) as u8);
    refused(&mk, BlockClass::Data, 77, &random);
}

#[test]
fn block_errors_leave_zeros() {
    let mk = seq::<32>(0x40);
    let mut blocks = vec![[0x33u8; BLOCK_LEN]; 2];
    assert_eq!(
        seal_blocks(
            &mk,
            BlockClass::Data,
            &[1, 2],
            &mut blocks,
            &mut BrokenEntropy
        ),
        Err(CryptoError::Entropy)
    );
    assert!(blocks.iter().all(|b| b.iter().all(|x| *x == 0)));
    let mut blocks = vec![[0x33u8; BLOCK_LEN]; 2];
    let mut rng = FixedEntropy::new(&[1]);
    assert_eq!(
        seal_blocks(&mk, BlockClass::Data, &[1], &mut blocks, &mut rng),
        Err(CryptoError::WrongLength)
    );
    assert!(blocks.iter().all(|b| b.iter().all(|x| *x == 0)));
    let mut blocks = vec![[0x33u8; BLOCK_LEN]; 1];
    assert_eq!(
        open_blocks(&mk, BlockClass::Data, &[1, 2], &mut blocks),
        Err(CryptoError::WrongLength)
    );
    assert!(blocks[0].iter().all(|x| *x == 0));
}

fn extent(start: u32, len: u32) -> Extent {
    Extent { start, len }
}

fn reference_superblock() -> Superblock {
    Superblock {
        lane: Lane::MAIN,
        keyring: AnchorCopy::B,
        groups: 2048,
        seq: 7,
        objects: vec![
            SbObject {
                kind: object_kind::DATABASE,
                id: 0,
                size: 1 << 20,
                extents: vec![extent(100, 200), extent(5000, 56)],
            },
            SbObject {
                kind: object_kind::WAL,
                id: 0,
                size: 0,
                extents: vec![extent(300, 64)],
            },
            SbObject {
                kind: object_kind::DOUBLEWRITE,
                id: 0,
                size: 262_144,
                extents: vec![extent(400, 64)],
            },
        ],
    }
}

fn main_anchors() -> Anchors {
    anchors(&seq::<32>(0x40), Lane::MAIN).unwrap() // [92982, 30576, 70962, 8921]
}

#[test]
fn superblock_matches_the_reference() {
    let sb = reference_superblock();
    let mut payload = [0xeeu8; BLOCK_PAYLOAD_LEN];
    sb.encode(2048, &main_anchors(), &mut payload).unwrap();
    assert_eq!(
        sha(&payload),
        "debed8b2793083b0407b41c9c700e8c7847674d36fdd72964589c72938a43992"
    );
    assert_eq!(
        &payload[..24],
        hex("010001030008000007000000000000000400000000000000").as_slice()
    );
    assert_eq!(
        &payload[832..848],
        hex("64000000c80000008813000038000000").as_slice()
    );
    assert_eq!(
        Superblock::parse(&payload, Lane::MAIN, 2048, &main_anchors()),
        Ok(sb.clone())
    );
    // Сам суперблок лежить на якорі A: смуга 0, індекс 92982 — фізичний блок 185905.
    let seed = seq::<32>(0x20);
    let at = physical(&seed, Lane::MAIN, main_anchors().superblock(AnchorCopy::A));
    assert_eq!(at, 185_905);
    assert_eq!(
        sha(&*sealed(BlockClass::Superblock, at, &payload)),
        "01bde4ae1db48adc185b75d84b9be20688e805c280a53979a0add5db225767ba"
    );
    assert_eq!(format!("{sb:?}"), "Superblock(..)");
}

#[test]
fn superblock_round_trips_at_the_limits() {
    let a = main_anchors();
    let empty = Superblock {
        lane: Lane::MAIN,
        keyring: AnchorCopy::A,
        groups: 1024,
        seq: 1,
        objects: vec![],
    };
    let mut payload = [0u8; BLOCK_PAYLOAD_LEN];
    empty.encode(1024, &a, &mut payload).unwrap();
    assert_eq!(Superblock::parse(&payload, Lane::MAIN, 4096, &a), Ok(empty));

    // 32 об'єкти, 408 екстентів по одному блоку, невідомий вид, розмір рівно місце.
    let mut objects = Vec::new();
    let mut next = 0u32;
    for n in 0..32u32 {
        let count = if n == 31 { 408 - 31 * 12 } else { 12 };
        let extents = (0..count)
            .map(|_| {
                next += 2;
                extent(next, 1)
            })
            .collect::<Vec<_>>();
        objects.push(SbObject {
            kind: 0x7000 + n as u16,
            id: u32::MAX - n,
            size: extents.len() as u64 * 4096,
            extents,
        });
    }
    let full = Superblock {
        lane: Lane::MAIN,
        keyring: AnchorCopy::B,
        groups: MAX_GROUPS,
        seq: u64::MAX,
        objects,
    };
    full.encode(MAX_GROUPS, &a, &mut payload).unwrap();
    assert_eq!(
        Superblock::parse(&payload, Lane::MAIN, MAX_GROUPS, &a),
        Ok(full.clone())
    );

    let mut too_many = full.clone();
    too_many.objects[0].extents.push(extent(1_000_000, 1));
    assert_eq!(
        too_many.encode(MAX_GROUPS, &a, &mut payload),
        Err(CryptoError::TooLarge)
    );
    assert!(payload.iter().all(|b| *b == 0));
    let mut too_many = full;
    too_many.objects.push(SbObject {
        kind: 0x7fff,
        id: 0,
        size: 0,
        extents: vec![],
    });
    assert_eq!(
        too_many.encode(MAX_GROUPS, &a, &mut payload),
        Err(CryptoError::TooLarge)
    );
}

/// Байтова мутація закодованого еталона має бути відкинута розбором.
fn mutated(f: impl FnOnce(&mut [u8; BLOCK_PAYLOAD_LEN])) -> Result<Superblock, CryptoError> {
    let mut payload = [0u8; BLOCK_PAYLOAD_LEN];
    reference_superblock()
        .encode(2048, &main_anchors(), &mut payload)
        .unwrap();
    f(&mut payload);
    Superblock::parse(&payload, Lane::MAIN, 2048, &main_anchors())
}

/// Зміна полів, що має бути відкинута і `encode`.
fn rejected(f: impl FnOnce(&mut Superblock)) {
    let mut sb = reference_superblock();
    f(&mut sb);
    let mut payload = [0x11u8; BLOCK_PAYLOAD_LEN];
    assert_eq!(
        sb.encode(2048, &main_anchors(), &mut payload),
        Err(CryptoError::Malformed)
    );
    assert!(payload.iter().all(|b| *b == 0));
}

#[test]
fn superblock_refuses_anything_else() {
    let m = CryptoError::Malformed;
    assert_eq!(mutated(|p| p[0] = 2), Err(CryptoError::UnsupportedVersion));
    assert_eq!(mutated(|p| p[1] = 1), Err(m));
    assert_eq!(mutated(|p| p[2] = 2), Err(m));
    assert_eq!(mutated(|p| p[3] = 33), Err(m));
    assert_eq!(mutated(|p| p[3] = 2), Err(m)); // третій запис не нулі
    assert_eq!(mutated(|p| p[3] = 4), Err(m)); // четвертий — вид 0
    assert_eq!(
        mutated(|p| p[4..8].copy_from_slice(&3072u32.to_le_bytes())),
        Err(m)
    ); // більше за файл
    assert_eq!(
        mutated(|p| p[4..8].copy_from_slice(&2049u32.to_le_bytes())),
        Err(m)
    );
    assert_eq!(
        mutated(|p| p[4..8].copy_from_slice(&0u32.to_le_bytes())),
        Err(m)
    );
    assert_eq!(mutated(|p| p[8..16].fill(0)), Err(m)); // seq 0
    assert_eq!(mutated(|p| p[16] = 3), Err(m)); // X не сума
    assert_eq!(
        mutated(|p| p[16..18].copy_from_slice(&409u16.to_le_bytes())),
        Err(m)
    );
    for at in [
        18,
        63,
        64 + 2,
        64 + 3,
        64 + 18,
        64 + 23,
        64 + 3 * 24,
        831,
        832 + 5 * 8,
        4095,
    ] {
        assert_eq!(mutated(|p| p[at] = 1), Err(m), "byte {at}");
    }
    assert_eq!(mutated(|p| p[836..840].fill(0)), Err(m)); // довжина 0
    // Довжина 0 в екстенті WAL розміру 0: інших порушень тут немає.
    assert_eq!(mutated(|p| p[852..856].fill(0)), Err(m));
    // Порядок записів: WAL перед базою.
    assert_eq!(
        mutated(|p| {
            let first: [u8; 24] = p[64..88].try_into().unwrap();
            p.copy_within(88..112, 64);
            p[88..112].copy_from_slice(&first);
        }),
        Err(m)
    );
    // Розмір більший за місце: 256 блоків — 1 048 576 Б, а тут на байт більше.
    assert_eq!(
        mutated(|p| p[72..80].copy_from_slice(&(256u64 * 4096 + 1).to_le_bytes())),
        Err(m)
    );
    assert_eq!(
        mutated(|p| p[72..80].copy_from_slice(&(256u64 * 4096).to_le_bytes())).map(|_| ()),
        Ok(())
    );

    rejected(|sb| sb.objects.swap(0, 1));
    rejected(|sb| sb.objects[2].kind = 1); // (1, 0) двічі
    rejected(|sb| sb.objects[0].kind = 0);
    rejected(|sb| sb.objects[0].extents[0].len = 0);
    rejected(|sb| sb.objects[1].extents[0] = extent(250, 64)); // перекриття
    rejected(|sb| sb.objects[1].extents[0] = extent(8900, 64)); // якір 8921
    rejected(|sb| sb.objects[1].extents[0] = extent(2048 * 128 - 63, 64)); // за смугою
    rejected(|sb| sb.objects[0].size = 256 * 4096 + 1);
    rejected(|sb| sb.groups = 4096);
    rejected(|sb| sb.seq = 0);

    let a = main_anchors();
    let mut payload = [0u8; BLOCK_PAYLOAD_LEN];
    reference_superblock()
        .encode(2048, &a, &mut payload)
        .unwrap();
    assert_eq!(Superblock::parse(&payload, lane(1), 2048, &a), Err(m));
    // Якорі іншої смуги, навіть з тим самим байтом смуги в суперблоці.
    let foreign = anchors(&seq::<32>(0x40), lane(1)).unwrap();
    assert_eq!(foreign.lane(), lane(1));
    assert_eq!(
        Superblock::parse(&payload, Lane::MAIN, 2048, &foreign),
        Err(m)
    );
    let mut out = [0u8; BLOCK_PAYLOAD_LEN];
    assert_eq!(
        reference_superblock().encode(2048, &foreign, &mut out),
        Err(m)
    );
    assert_eq!(Superblock::parse(&payload, Lane::MAIN, 1024, &a), Err(m));
    assert!(Superblock::parse(&payload, Lane::MAIN, 4096, &a).is_ok()); // контейнер виріс
}

#[test]
fn superblock_keeps_unknown_kinds() {
    let mut sb = reference_superblock();
    sb.objects.push(SbObject {
        kind: 0xbeef,
        id: 3,
        size: 1,
        extents: vec![extent(600, 1)],
    });
    let mut payload = [0u8; BLOCK_PAYLOAD_LEN];
    sb.encode(2048, &main_anchors(), &mut payload).unwrap();
    assert_eq!(
        Superblock::parse(&payload, Lane::MAIN, 2048, &main_anchors()),
        Ok(sb)
    );
}

#[test]
fn the_newer_superblock_wins() {
    let older = reference_superblock();
    let mut newer = older.clone();
    newer.seq = 8;
    let pick =
        |a: Result<Superblock, CryptoError>, b| choose_superblock(a, b).map(|(sb, c)| (sb.seq, c));
    assert_eq!(
        pick(Ok(older.clone()), Ok(newer.clone())),
        Ok((8, AnchorCopy::B))
    );
    assert_eq!(
        pick(Ok(newer.clone()), Ok(older.clone())),
        Ok((8, AnchorCopy::A))
    );
    let (u, mf, v) = (
        CryptoError::Unauthentic,
        CryptoError::Malformed,
        CryptoError::UnsupportedVersion,
    );
    assert_eq!(pick(Ok(older.clone()), Err(u)), Ok((7, AnchorCopy::A)));
    assert_eq!(pick(Err(u), Ok(older.clone())), Ok((7, AnchorCopy::B)));
    assert_eq!(pick(Ok(older.clone()), Ok(older.clone())), Err(mf));
    // Відкрита, але не розібрана копія — не привід відкотитись на другу.
    assert_eq!(pick(Err(mf), Ok(older.clone())), Err(mf));
    assert_eq!(pick(Ok(older.clone()), Err(mf)), Err(mf));
    assert_eq!(pick(Ok(older.clone()), Err(v)), Err(v));
    assert_eq!(pick(Err(v), Ok(older)), Err(v));
    assert_eq!(pick(Err(u), Err(u)), Err(u));
    assert_eq!(pick(Err(mf), Err(u)), Err(mf));
    assert_eq!(pick(Err(u), Err(mf)), Err(mf));
    assert_eq!(pick(Err(u), Err(v)), Err(v));
    assert_eq!(pick(Err(mf), Err(v)), Err(v));
}

#[test]
fn partial_growth_rounds_down_to_whole_gib() {
    let gib = 1_084_227_584u64;
    assert_eq!(container_groups_floor(gib), Ok(1024));
    assert_eq!(container_groups_floor(2 * gib - 1), Ok(1024));
    assert_eq!(container_groups_floor(13 * gib + 4136), Ok(13 * 1024));
    for bad in [0, gib - 1, 1025 * gib, u64::MAX] {
        assert_eq!(container_groups_floor(bad), Err(CryptoError::Malformed));
    }
}

#[test]
fn opening_each_block_survives_a_torn_one() {
    let mk = seq::<32>(0x40);
    let numbers = [5u64, 6, 7];
    let mut blocks = vec![[0u8; BLOCK_LEN]; 3];
    for block in &mut blocks {
        block[PAYLOAD_START..PAYLOAD_START + BLOCK_PAYLOAD_LEN].fill(0x77);
    }
    let mut rng = FixedEntropy::new(&seq::<64>(0));
    seal_blocks(&mk, BlockClass::Data, &numbers, &mut blocks, &mut rng).unwrap();
    blocks[1][2000] ^= 1;
    let mut opened = [true; 3];
    open_blocks_each(&mk, BlockClass::Data, &numbers, &mut blocks, &mut opened).unwrap();
    assert_eq!(opened, [true, false, true]);
    for (block, expected) in blocks.iter().zip([0x77, 0, 0x77]) {
        let payload = &block[PAYLOAD_START..PAYLOAD_START + BLOCK_PAYLOAD_LEN];
        assert!(payload.iter().all(|b| *b == expected));
    }
    let mut short = [true; 2];
    assert_eq!(
        open_blocks_each(&mk, BlockClass::Data, &numbers, &mut blocks, &mut short),
        Err(CryptoError::WrongLength)
    );
    assert_eq!(short, [false; 2]);
    assert!(blocks.iter().flatten().all(|b| *b == 0));
}

#[test]
fn noise_differs_every_time_and_opens_as_nothing() {
    let mut a = vec![[0x11u8; BLOCK_LEN]; 2];
    noise_blocks(&mut a, &mut crate::OsEntropy).unwrap();
    let mut b = a.clone();
    noise_blocks(&mut b, &mut crate::OsEntropy).unwrap();
    assert_ne!(a[0], a[1]);
    assert_ne!(a, b);
    refused(&seq::<32>(0x40), BlockClass::Data, 0, &a[0]);
    assert_eq!(
        noise_blocks(&mut a, &mut BrokenEntropy),
        Err(CryptoError::Entropy)
    );
    assert!(a.iter().flatten().all(|x| *x == 0));
}

fn manifest() -> DwManifest {
    DwManifest {
        seq: 7,
        entries: vec![
            DwEntry {
                home: 100,
                nonce: seq(0x80),
            },
            DwEntry {
                home: 101,
                nonce: seq(0x90),
            },
            DwEntry {
                home: 5000,
                nonce: seq(0xa0),
            },
        ],
    }
}

#[test]
fn manifest_matches_the_reference() {
    let mut out = [0xeeu8; BLOCK_PAYLOAD_LEN];
    manifest().encode(&mut out).unwrap();
    assert_eq!(
        &out[..16],
        hex("01000300000000000700000000000000").as_slice()
    );
    assert_eq!(
        &out[64..112],
        hex("64000000808182838485868788898a8b65000000909192939495969798999a9b88130000a0a1a2a3a4a5a6a7a8a9aaab").as_slice()
    );
    assert_eq!(
        sha(&out),
        "9fedc9cb96d0a55aa957f5f9c24d91995c77053e5b862e61ccd69d798d081691"
    );
    assert_eq!(DwManifest::parse(&out), Ok(manifest()));
    assert_eq!(format!("{:?}", manifest()), "DwManifest(..)");
    let mut full = DwManifest {
        seq: u64::MAX,
        entries: (0..252u32)
            .map(|i| DwEntry {
                home: 2 * i,
                nonce: core::array::from_fn(|j| (i as usize + j) as u8),
            })
            .collect(),
    };
    full.encode(&mut out).unwrap();
    assert_eq!(
        sha(&out),
        "a569e1d8c0e84b34ff764dc8948f00c5adeec091b6611735cb26d173eb81cb53"
    );
    full.entries.push(DwEntry {
        home: 9999,
        nonce: [0; 12],
    });
    assert_eq!(full.encode(&mut out), Err(CryptoError::TooLarge));
    assert!(out.iter().all(|b| *b == 0));
}

#[test]
fn manifest_refuses_anything_else() {
    let mutated = |f: &dyn Fn(&mut [u8; BLOCK_PAYLOAD_LEN])| {
        let mut out = [0u8; BLOCK_PAYLOAD_LEN];
        manifest().encode(&mut out).unwrap();
        f(&mut out);
        DwManifest::parse(&out)
    };
    let m = CryptoError::Malformed;
    assert_eq!(mutated(&|p| p[0] = 2), Err(CryptoError::UnsupportedVersion));
    for at in [1, 4, 7, 16, 63, 64 + 3 * 16, 4095] {
        assert_eq!(mutated(&|p| p[at] = 1), Err(m), "byte {at}");
    }
    assert_eq!(mutated(&|p| p[2] = 0), Err(m));
    assert_eq!(mutated(&|p| p[2] = 2), Err(m)); // третій запис не нулі
    assert_eq!(mutated(&|p| p[2] = 253), Err(m));
    assert_eq!(mutated(&|p| p[8] = 0), Err(m)); // seq 0
    assert_eq!(mutated(&|p| p[64] = 101), Err(m)); // рівні home
    assert_eq!(mutated(&|p| p[64] = 102), Err(m)); // не за зростанням
    let mut out = [1u8; BLOCK_PAYLOAD_LEN];
    for bad in [
        DwManifest {
            seq: 1,
            entries: vec![],
        },
        DwManifest {
            seq: 0,
            ..manifest()
        },
    ] {
        assert_eq!(bad.encode(&mut out), Err(m));
    }
}
