//! Довільні 136 Б у розбір запису слота: жодної паніки, а успішний розбір канонічний — запис,
//! зібраний назад із розібраних полів, дає ті самі байти.
#![no_main]

use kg_crypto::{
    RECORD_LEN, ReserveProfile, SlotRecord, parse_record, write_duress_record, write_profile_record,
};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: [u8; RECORD_LEN]| {
    let mut again = [0u8; RECORD_LEN];
    match parse_record(&bytes) {
        Ok(SlotRecord::Profile(p)) => {
            write_profile_record(p.known_slots, p.mk, p.cont_seed, &mut again)
        }
        Ok(SlotRecord::Duress(d)) => {
            let reserve = d.reserve.map(|r| ReserveProfile {
                mk: r.mk,
                cont_seed: r.cont_seed,
            });
            write_duress_record(d.actions, reserve, &mut again);
        }
        Err(_) => return,
    }
    assert_eq!(again, bytes);
});
