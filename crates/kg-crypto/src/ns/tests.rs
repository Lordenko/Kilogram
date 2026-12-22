use sha2::{Digest, Sha256};

use super::*;
use crate::testutil::{BrokenEntropy, FixedEntropy, hex};

fn seq<const N: usize>(from: u8) -> [u8; N] {
    core::array::from_fn(|i| from.wrapping_add(i as u8))
}

fn plugin(id: u32) -> Namespace {
    Namespace::new(KeyKind::PLUGIN, id).unwrap()
}

fn seal(key: &[u8; 32], ns: Namespace, name: &[u8], value: &[u8]) -> ([u8; 32], Vec<u8>) {
    let mut tag = [0u8; 32];
    let mut out = vec![0u8; ns_sealed_len(name.len(), value.len()).unwrap()];
    seal_ns_value(
        key,
        ns,
        name,
        value,
        &mut FixedEntropy::new(&[9, 8, 7]),
        &mut tag,
        &mut out,
    )
    .unwrap();
    (tag, out)
}

fn open(
    key: &[u8; 32],
    ns: Namespace,
    tag: &[u8; 32],
    sealed: &[u8],
) -> (Result<NsEntry, CryptoError>, Vec<u8>) {
    let len = ns_plain_len(sealed.len()).unwrap_or(0);
    let mut work = vec![0xaa; len];
    let result = open_ns_value(key, ns, tag, sealed, &mut work);
    if result.is_err() {
        assert!(work.iter().all(|b| *b == 0), "work is wiped");
    }
    (result, work)
}

/// Блоб із довільним відкритим текстом під справжнім ключем: автентичний, але не обов'язково
/// канонічний — такого не пише ніхто, крім цього тесту.
fn seal_raw(key: &[u8; 32], ns: Namespace, tag: &[u8; 32], plain: &[u8]) -> Vec<u8> {
    let mut body = plain.to_vec();
    let nonce = [5u8; NONCE_LEN];
    let aad = aad(ns, tag);
    let t = with_xchacha(
        |k| seal_key(key, ns, k),
        |cipher| {
            cipher
                .encrypt_inout_detached(&XNonce::from(nonce), &aad, body.as_mut_slice().into())
                .map_err(|_| CryptoError::TooLarge)
        },
    )
    .unwrap();
    [&[VERSION][..], &nonce, &body, &t].concat()
}

// Пораховано незалежно: Python `hmac` (HKDF-Expand, HMAC), libsodium
// `crypto_aead_xchacha20poly1305_ietf_encrypt`.
#[test]
fn matches_the_independent_vectors() {
    let key = seq::<32>(0x40);
    let ns = plugin(7);
    let mut k = [0u8; 32];
    seal_key(&key, ns, &mut k).unwrap();
    assert_eq!(
        k.as_slice(),
        hex("6c3d6146dcd7d63b1b2a3f06793e1fdc065c210ebdeae9f2c1057b7d1c49a756")
    );
    hkdf_expand_sha256(&key, &[label::NS_TAG, &ns.bytes()], &mut k).unwrap();
    assert_eq!(
        k.as_slice(),
        hex("75212695d3dcd57ebe82e10a926e49a4fb6c4cb5b1adb6410f03459f229aebf0")
    );
    let mut tag = [0u8; 32];
    let mut out = vec![0u8; ns_sealed_len(5, 4).unwrap()];
    seal_ns_value(
        &key,
        ns,
        b"theme",
        b"dark",
        &mut FixedEntropy::new(&seq::<24>(0x80)),
        &mut tag,
        &mut out,
    )
    .unwrap();
    assert_eq!(
        tag.as_slice(),
        hex("c596ea17d8b2a84f837361009dddf7d30370fbf49b84306065ac48229e21a80c")
    );
    assert_eq!(out.len(), 105);
    assert_eq!(
        Sha256::digest(&out).as_slice(),
        hex("c5b049f95b289dfc5da035a2951fa8fa8060ae9c61d03107da6dbe7ad760c0c8")
    );
}

#[test]
fn format_constants_are_frozen() {
    assert_eq!(label::NS_SEAL, b"kg/ns-seal/v1");
    assert_eq!(label::NS_TAG, b"kg/ns-tag/v1");
    assert_eq!(
        padme((HEAD_LEN + NS_MAX_NAME_LEN + NS_MAX_VALUE_LEN) as u64),
        Some(MAX_PLAIN as u64)
    );
    assert_eq!(
        ns_sealed_len(NS_MAX_NAME_LEN, NS_MAX_VALUE_LEN),
        Ok(NS_MAX_SEALED_LEN)
    );
    assert_eq!(ns_sealed_len(0, 0), Ok(MIN_PLAIN + OVERHEAD));
    assert_eq!(
        ns_sealed_len(NS_MAX_NAME_LEN + 1, 0),
        Err(CryptoError::TooLarge)
    );
    assert_eq!(
        ns_sealed_len(0, NS_MAX_VALUE_LEN + 1),
        Err(CryptoError::TooLarge)
    );
}

#[test]
fn only_namespace_kinds_are_namespaces() {
    for code in 1..=12 {
        let kind = KeyKind::new(code).unwrap();
        let expected = matches!(code, 3 | 5 | 6 | 9);
        assert_eq!(Namespace::new(kind, 3).is_some(), expected, "kind {code}");
    }
    assert_eq!(format!("{:?}", plugin(123_456)), "Namespace(..)");
    let entry = NsEntry {
        name: 6..11,
        value: 11..99,
    };
    assert_eq!(format!("{entry:?}"), "NsEntry(..)");
}

#[test]
fn round_trip_at_the_boundaries() {
    let key = seq::<32>(1);
    let ns = Namespace::new(KeyKind::PREFS, 0).unwrap();
    for (n, v) in [
        (0, 0),
        (1, 0),
        (0, 1),
        (58, 0),
        (59, 0),
        (256, 65_536),
        (13, 1000),
    ] {
        let name: Vec<u8> = (0..n).map(|i| (i % 251) as u8).collect();
        let value: Vec<u8> = (0..v).map(|i| (i % 253) as u8 ^ 0x5a).collect();
        let (tag, sealed) = seal(&key, ns, &name, &value);
        assert_eq!(sealed.len(), ns_sealed_len(n, v).unwrap());
        let (entry, work) = open(&key, ns, &tag, &sealed);
        let entry = entry.unwrap();
        assert_eq!(&work[entry.name], name.as_slice());
        assert_eq!(&work[entry.value], value.as_slice());
        let mut again = [0u8; 32];
        ns_name_tag(&key, ns, &name, &mut again).unwrap();
        assert_eq!(again, tag);
    }
}

#[test]
fn blob_does_not_move_between_namespaces_or_names() {
    // Ті самі байти ключа в кількох просторах — як після бага чи відновлення.
    let key = seq::<32>(1);
    let (tag, sealed) = seal(&key, plugin(1), b"a", b"secret");
    for other in [
        plugin(2),
        Namespace::new(KeyKind::AUTH, 1).unwrap(),
        Namespace::new(KeyKind::DESIGNS, 1).unwrap(),
        Namespace::new(KeyKind::PREFS, 1).unwrap(),
    ] {
        assert_eq!(
            open(&key, other, &tag, &sealed).0,
            Err(CryptoError::Unauthentic)
        );
        let mut other_tag = [0u8; 32];
        ns_name_tag(&key, other, b"a", &mut other_tag).unwrap();
        assert_ne!(other_tag, tag, "tags do not link across namespaces");
    }
    // Блоб імені «a», покладений у рядок імені «b».
    let (tag_b, _) = seal(&key, plugin(1), b"b", b"other");
    assert_eq!(
        open(&key, plugin(1), &tag_b, &sealed).0,
        Err(CryptoError::Unauthentic)
    );
    assert_eq!(
        open(&seq(2), plugin(1), &tag, &sealed).0,
        Err(CryptoError::Unauthentic)
    );
}

#[test]
fn tampering_truncation_and_version() {
    let key = seq::<32>(1);
    let ns = plugin(4);
    let (tag, sealed) = seal(&key, ns, b"name", b"value");
    for at in [1, 24, 25, 60, sealed.len() - 17, sealed.len() - 1] {
        let mut bad = sealed.clone();
        bad[at] ^= 1;
        assert_eq!(
            open(&key, ns, &tag, &bad).0,
            Err(CryptoError::Unauthentic),
            "byte {at}"
        );
    }
    let mut bad = sealed.clone();
    bad[0] = 2;
    assert_eq!(
        open(&key, ns, &tag, &bad).0,
        Err(CryptoError::UnsupportedVersion)
    );
    for len in 0..sealed.len() + 70 {
        if len == sealed.len() {
            continue;
        }
        let mut cut = sealed.clone();
        cut.resize(len, 0);
        let mut work = vec![0xaa; 200];
        let result = open_ns_value(&key, ns, &tag, &cut, &mut work);
        assert!(result.is_err(), "length {len}");
        assert!(work.iter().all(|b| *b == 0));
        let expected = len.checked_sub(OVERHEAD).is_some_and(|p| {
            (MIN_PLAIN..=MAX_PLAIN).contains(&p) && padme(p as u64) == Some(p as u64)
        });
        assert_eq!(ns_plain_len(len).is_ok(), expected, "length {len}");
    }
    let mut short = vec![0xaa; ns_plain_len(sealed.len()).unwrap() - 1];
    assert_eq!(
        open_ns_value(&key, ns, &tag, &sealed, &mut short),
        Err(CryptoError::WrongLength)
    );
    assert!(short.iter().all(|b| *b == 0));
}

#[test]
fn authentic_but_non_canonical_is_refused_and_wiped() {
    let key = seq::<32>(1);
    let ns = plugin(4);
    let mut tag = [0u8; 32];
    ns_name_tag(&key, ns, b"ab", &mut tag).unwrap();
    let canonical = |name: &[u8], value: &[u8]| {
        let mut plain = vec![0u8; plain_len(name.len(), value.len()).unwrap()];
        write_plain(&mut plain, name, value).unwrap();
        plain
    };
    // Контроль: канонічний текст через той самий помічник відкривається.
    let good = seal_raw(&key, ns, &tag, &canonical(b"ab", b"v"));
    assert!(open(&key, ns, &tag, &good).0.is_ok());

    let mut padding = canonical(b"ab", b"v");
    *padding.last_mut().unwrap() = 1;
    let mut long_name = canonical(b"ab", b"v");
    long_name[0] = 0xff;
    let mut long_value = canonical(b"ab", b"v");
    long_value[2] = 60;
    let mut longer = canonical(b"ab", b"v");
    longer.resize(80, 0);
    for plain in [
        padding,
        long_name,
        long_value,
        longer,
        // Ім'я всередині — не те, що дало тег.
        canonical(b"ac", b"v"),
    ] {
        let sealed = seal_raw(&key, ns, &tag, &plain);
        let mut work = vec![0xaa; plain.len()];
        assert!(
            open_ns_value(&key, ns, &tag, &sealed, &mut work).is_err(),
            "{plain:?}"
        );
        assert!(work.iter().all(|b| *b == 0));
    }
}

#[test]
fn seal_errors_wipe_the_output() {
    let key = seq::<32>(1);
    let ns = plugin(4);
    let mut tag = [0u8; 32];
    let len = ns_sealed_len(1, 1).unwrap();
    let mut out = vec![0xaa; len + 1];
    assert_eq!(
        seal_ns_value(
            &key,
            ns,
            b"a",
            b"b",
            &mut FixedEntropy::new(&[1]),
            &mut tag,
            &mut out
        ),
        Err(CryptoError::WrongLength)
    );
    assert!(out.iter().all(|b| *b == 0));
    let mut out = vec![0xaa; len];
    assert_eq!(
        seal_ns_value(&key, ns, b"a", b"b", &mut BrokenEntropy, &mut tag, &mut out),
        Err(CryptoError::Entropy)
    );
    assert!(out.iter().all(|b| *b == 0));
    let mut out = vec![0xaa; 8];
    assert_eq!(
        seal_ns_value(
            &key,
            ns,
            &[0; NS_MAX_NAME_LEN + 1],
            b"",
            &mut BrokenEntropy,
            &mut tag,
            &mut out
        ),
        Err(CryptoError::TooLarge)
    );
    assert!(out.iter().all(|b| *b == 0));
    assert_eq!(
        ns_name_tag(&key, ns, &[0; NS_MAX_NAME_LEN + 1], &mut tag),
        Err(CryptoError::TooLarge)
    );
}

#[test]
fn nonce_is_fresh_for_every_seal() {
    let key = seq::<32>(1);
    let ns = plugin(4);
    let mut a = vec![0u8; ns_sealed_len(1, 1).unwrap()];
    let mut b = a.clone();
    let mut tag = [0u8; 32];
    seal_ns_value(
        &key,
        ns,
        b"a",
        b"b",
        &mut crate::OsEntropy,
        &mut tag,
        &mut a,
    )
    .unwrap();
    seal_ns_value(
        &key,
        ns,
        b"a",
        b"b",
        &mut crate::OsEntropy,
        &mut tag,
        &mut b,
    )
    .unwrap();
    assert_ne!(a[1..25], b[1..25]);
    assert_ne!(a, b);
}
