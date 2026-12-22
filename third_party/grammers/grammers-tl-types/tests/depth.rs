use grammers_tl_types::deserialize::{Error, MAX_DEPTH};
use grammers_tl_types::{Deserializable, Identifiable, Serializable, enums, types};

/// `depth` вкладених одне в одне `textBold`, а всередині — `textEmpty`.
fn nested(depth: usize) -> Vec<u8> {
    let mut bytes = types::TextBold::CONSTRUCTOR_ID.to_bytes().repeat(depth);
    enums::RichText::TextEmpty.serialize(&mut |b: &[u8]| bytes.extend(b));
    bytes
}

#[test]
fn nesting_is_bounded() {
    let limit = usize::from(MAX_DEPTH);
    assert!(enums::RichText::from_bytes(&nested(limit - 1)).is_ok());
    for depth in [limit, limit + 1, 1_000_000] {
        assert_eq!(
            enums::RichText::from_bytes(&nested(depth)),
            Err(Error::TooDeep)
        );
    }
    // Рівні рахуються вкладені, а не всі підряд.
    let many = vec![enums::RichText::TextEmpty; 1_000].to_bytes();
    assert!(Vec::<enums::RichText>::from_bytes(&many).is_ok());
}
