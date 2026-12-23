use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use kg_crypto::{KEY_LEN, Namespace, PREFIX_LEN, randomize_slot};
use kg_platform::CellsError;
use kg_store::chats::{Change, SyncState};
use kg_store::{ContainerError, StoreError};

use super::*;
use crate::testhost::{
    Disk, Rng, TestHost, World, new_password, params, password, share_arena, vault,
};

const MAIN: &str = "основний пароль";
const OTHER: &str = "зовсім інший пароль";
/// Більше потоків уперлись би в ліміт заблокованої пам'яті.
const MAX_CRASH_WORKERS: usize = 8;

/// Прив'язане до чипа, якщо він у цього світу є.
fn create(host: &TestHost) -> Unlocked<Disk> {
    let bind = host.world().pepper != PepperKind::None;
    vault(host)
        .create(&new_password(MAIN), params(), 1, bind, &mut |_| ())
        .unwrap()
}

/// Світ без чипа й такий самий із ним.
fn both_kinds(seed: u64) -> [TestHost; 2] {
    let bound = TestHost::new(seed);
    bound.world().pepper = PepperKind::Tpm2;
    [TestHost::new(seed), bound]
}

fn unlock(vault: &mut Vault<TestHost>, input: &str) -> Result<Unlocked<Disk>, VaultError> {
    let checked = vault.check(&password(input))?;
    Ok(vault.open(checked)?.profile.expect("a profile"))
}

fn put(open: &mut Unlocked<Disk>, name: &[u8], value: &[u8]) {
    let (db, keys) = open.parts().unwrap();
    let prefs = Namespace::new(KeyKind::PREFS, 0).unwrap();
    let store = db.namespace(prefs, &keys).unwrap();
    store.put(name, value, &mut Rng(9)).unwrap();
}

fn get(open: &mut Unlocked<Disk>, name: &[u8]) -> Option<Vec<u8>> {
    let (db, keys) = open.parts().unwrap();
    let prefs = Namespace::new(KeyKind::PREFS, 0).unwrap();
    let store = db.namespace(prefs, &keys).unwrap();
    store.get(name).unwrap().map(|v| v.value().to_vec())
}

const WRONG: VaultError = VaultError::WrongPassword { erase: false };

#[test]
fn create_lock_unlock_keeps_data() {
    let host = TestHost::new(1);
    let mut v = vault(&host);
    assert_eq!(v.exists(), Ok(false));
    assert_eq!(v.check(&password(MAIN)).unwrap_err(), VaultError::NoVault);
    let mut open = create(&host);
    put(&mut open, b"theme", b"dark");
    open.lock().unwrap();

    let mut v = vault(&host);
    assert_eq!(v.exists(), Ok(true));
    let again = v.create(&new_password(MAIN), params(), 1, false, &mut |_| ());
    assert_eq!(again.unwrap_err(), VaultError::Exists);
    assert_eq!(unlock(&mut v, OTHER).unwrap_err(), WRONG);
    let mut open = unlock(&mut v, MAIN).unwrap();
    assert_eq!(get(&mut open, b"theme").unwrap(), b"dark");
    assert_eq!(format!("{open:?} {v:?}"), "Unlocked(..) Vault(..)");
    open.lock().unwrap();
}

#[test]
fn container_sizes() {
    let mut v = vault(&TestHost::new(2));
    for gib in [0, 3, 64, u32::MAX] {
        let result = v.create(&new_password(MAIN), params(), gib, false, &mut |_| ());
        assert_eq!(result.unwrap_err(), VaultError::Size);
    }
    let gib = 1u64 << 30;
    for (free, min, expected) in [
        (gib, 2, None),
        (5 * gib / 2, 2, Some(2)),
        (9 * gib, 2, Some(2)),
        (17 * gib, 2, Some(4)),
        (100 * gib, 2, Some(16)),
        (4000 * gib, 2, Some(32)),
        (2 * gib, 1, Some(1)),
    ] {
        assert_eq!(suggested_gib(free, min), expected, "{free}");
        // Рекомендований — завжди серед запропонованих.
        assert_eq!(offered_gib(free, min).next().is_some(), expected.is_some());
        assert!(expected.is_none_or(|gib| offered_gib(free, min).any(|o| o == gib)));
    }
    assert!(offered_gib(9 * gib, 2).eq([2, 4, 8]));
}

#[test]
fn password_change() {
    let host = TestHost::new(3);
    let mut open = create(&host);
    put(&mut open, b"k", b"v");
    let mut v = vault(&host);
    let before = host.world().header.clone().unwrap();
    for (current, new, error) in [
        (OTHER, "третій пароль", WRONG),
        (MAIN, MAIN, VaultError::PasswordInUse),
    ] {
        let result = v.change_password(&open, &password(current), &new_password(new));
        assert_eq!(result.unwrap_err(), error);
        assert_eq!(host.world().header.as_ref(), Some(&before));
    }
    let changed = v.change_password(&open, &password(MAIN), &new_password(OTHER));
    assert_eq!(changed.unwrap(), PasswordChanged { old_wiped: true });
    // Змінився лише свій слот: інші профілі цей пароль не стосується.
    let after = host.world().header.clone().unwrap();
    assert_eq!(before[..64], after[..64]);
    assert_ne!(before[64..240], after[64..240]);
    assert_eq!(before[240..], after[240..]);
    open.lock().unwrap();
    assert_eq!(unlock(&mut v, MAIN).unwrap_err(), WRONG);
    let mut open = unlock(&mut v, OTHER).unwrap();
    assert_eq!(get(&mut open, b"k").unwrap(), b"v");
}

/// Запечатує запис у слот `slot` наявного сховища під паролем `input`.
fn plant(host: &TestHost, slot: u8, input: &str, record: &[u8; RECORD_LEN]) {
    let v = vault(host);
    let mut header = v.header().unwrap();
    let kek = v.kek(&header, &password(input)).unwrap();
    let slot = SlotIndex::new(slot).unwrap();
    seal_slot(&mut header, slot, kek.expose(), record, &mut Rng(77)).unwrap();
    host.world().header = Some(header.to_vec());
}

fn profile(known: &[u8], mk: u8) -> [u8; RECORD_LEN] {
    let known = known.iter().fold(SlotMask::EMPTY, |mask, i| {
        mask.with(SlotIndex::new(*i).unwrap())
    });
    let mut record = [0; RECORD_LEN];
    write_profile_record(known, &[mk; KEY_LEN], &[2; KEY_LEN], &mut record);
    record
}

/// Пароль, що збігся з прихованим профілем, приймається мовчки: відмова видала б його.
#[test]
fn new_password_equal_to_an_unknown_slot_is_not_refused() {
    let host = TestHost::new(4);
    let open = create(&host);
    plant(&host, 8, OTHER, &profile(&[0, 8], 7));
    let mut v = vault(&host);
    // Чужий пароль — не «поточний», хоч щось він і відкриває: і відповідь, і лічильник — як від
    // пароля, що не відкриває нічого.
    let mut counted = Vec::new();
    for current in [OTHER, "пароль ні від чого"] {
        let result = v.change_password(&open, &password(current), &new_password("третій пароль"));
        assert_eq!(result.unwrap_err(), WRONG);
        counted.push(host.world().attempts.as_ref().unwrap()[4]);
    }
    assert_eq!(counted, [1, 2]);
    v.change_password(&open, &password(MAIN), &new_password(OTHER))
        .unwrap();
    open.lock().unwrap();
    unlock(&mut v, OTHER).unwrap().lock().unwrap();
}

#[test]
fn strange_records_do_not_open() {
    let host = TestHost::new(5);
    drop(create(&host));
    // Профіль, що не знає власного слота; профіль, якого в контейнері немає.
    plant(&host, 1, "пароль без слота", &profile(&[0], 7));
    plant(&host, 9, "пароль без тома", &profile(&[9], 7));
    let mut v = vault(&host);
    let no_volume = VaultError::Store(StoreError::Container(ContainerError::NoVolume));
    for (input, error) in [
        ("пароль без слота", VaultError::Damaged),
        ("пароль без тома", no_volume),
    ] {
        assert_eq!(unlock(&mut v, input).unwrap_err(), error);
    }
    // Жоден із них не зашкодив справжньому.
    unlock(&mut v, MAIN).unwrap().lock().unwrap();
    let mut header = v.header().unwrap();
    randomize_slot(&mut header, SlotIndex::new(0).unwrap(), &mut Rng(5)).unwrap();
    host.world().header = Some(header.to_vec());
    assert_eq!(unlock(&mut v, MAIN).unwrap_err(), WRONG);
    host.world().header = Some(vec![2; HEADER_LEN]);
    assert_eq!(unlock(&mut v, MAIN).unwrap_err(), VaultError::Newer);
    for broken in [vec![0; 10], vec![0; HEADER_LEN]] {
        host.world().header = Some(broken);
        assert_eq!(unlock(&mut v, MAIN).unwrap_err(), VaultError::Damaged);
    }
}

/// Стерти без пароля можна лише те, чого вже ніхто не відкриє (`AUDIT.md` D43).
#[test]
fn only_an_unreadable_header_is_dead() {
    let host = TestHost::new(17);
    let v = vault(&host);
    assert!(!v.is_dead(), "no vault");
    drop(create(&host));
    let good = host.world().header.clone().unwrap();
    let mut no_slots = good.clone();
    no_slots[PREFIX_LEN..].fill(7);
    for (header, dead, what) in [
        (good.clone(), false, "as created"),
        // Пароль нічого не відкриє, але це видно лише з паролем.
        (no_slots, false, "without slots"),
        (vec![2; HEADER_LEN], false, "newer"),
        (vec![0; HEADER_LEN], true, "wiped"),
        (good[..HEADER_LEN - 1].to_vec(), true, "cut"),
        (Vec::new(), true, "empty"),
    ] {
        host.world().header = Some(header);
        assert_eq!(v.is_dead(), dead, "{what}");
    }
    // Збій диска минає, а стертого не повернути.
    host.world().unreadable = Some(SmallFile::Header);
    assert!(!v.is_dead(), "a failing disk");
}

#[test]
fn attempts_are_counted_before_the_answer_and_survive_a_restart() {
    let host = TestHost::new(6);
    create(&host).lock().unwrap();
    let mut v = vault(&host);
    for _ in 0..4 {
        assert_eq!(unlock(&mut v, OTHER).unwrap_err(), WRONG);
    }
    let wait = VaultError::Wait(Duration::from_secs(30));
    // І правильний пароль чекає, і новий процес; сама відмова спробою не рахується.
    assert_eq!(unlock(&mut v, MAIN).unwrap_err(), wait);
    let mut v = vault(&host);
    assert_eq!(unlock(&mut v, MAIN).unwrap_err(), wait);
    host.world().attempts = None;
    let mut v = vault(&host);
    assert_eq!(unlock(&mut v, MAIN).unwrap_err(), wait);
    host.pass(29);
    assert_eq!(v.wait(), Duration::from_secs(1));
    host.pass(1);
    unlock(&mut v, MAIN).unwrap().lock().unwrap();
    assert_eq!(v.wait(), Duration::ZERO);
    assert_eq!(host.world().attempts.as_ref().unwrap()[4..8], [0; 4]);
}

/// Диск не пише — лічильник живе в пам'яті, а власника пускає.
#[test]
fn unwritable_counter_still_counts() {
    let host = TestHost::new(7);
    create(&host).lock().unwrap();
    let mut v = vault(&host);
    let steps = host.world().steps;
    host.world().fail_at = Some(steps);
    for _ in 0..4 {
        assert_eq!(v.check(&password(OTHER)).unwrap_err(), WRONG);
    }
    let wait = VaultError::Wait(Duration::from_secs(30));
    assert_eq!(v.check(&password(OTHER)).unwrap_err(), wait);
    host.pass(30);
    v.check(&password(MAIN)).unwrap();
}

#[test]
fn erase_after_is_reported_only_when_set_and_reached() {
    let host = TestHost::new(8);
    let open = create(&host);
    let mut v = vault(&host);
    assert_eq!(v.erase_after(), None);
    assert_eq!(
        v.set_erase_after(&open, Some(4), None).unwrap_err(),
        VaultError::Size
    );
    v.set_erase_after(&open, Some(5), None).unwrap();
    open.lock().unwrap();
    let mut v = vault(&host);
    assert_eq!(v.erase_after(), Some(5));
    for n in 1..=5 {
        let wait = v.wait().as_secs();
        host.pass(wait);
        let erase = n == 5;
        assert_eq!(
            unlock(&mut v, OTHER).unwrap_err(),
            VaultError::WrongPassword { erase }
        );
    }
}

/// Межу послаблює лише той, хто знає пароль, а посилити можна й без нього (`AUDIT.md` S165).
#[test]
fn a_weaker_limit_needs_the_password() {
    let host = TestHost::new(17);
    let open = create(&host);
    let mut v = vault(&host);
    v.set_erase_after(&open, Some(8), None).unwrap();
    v.set_erase_after(&open, Some(6), None).unwrap();
    for weaker in [Some(7), None] {
        assert_eq!(v.set_erase_after(&open, weaker, None).unwrap_err(), WRONG);
        let guess = v.set_erase_after(&open, weaker, Some(&password(OTHER)));
        assert_eq!(guess.unwrap_err(), WRONG);
    }
    assert_eq!(vault(&host).erase_after(), Some(6));
    // Спроба без пароля невдачею не рахується, а з чужим — так само, як і всюди.
    assert_eq!(host.world().attempts.as_ref().unwrap()[4], 2);
    let main = password(MAIN);
    v.set_erase_after(&open, Some(10), Some(&main)).unwrap();
    assert_eq!(vault(&host).erase_after(), Some(10));
    v.set_erase_after(&open, None, Some(&main)).unwrap();
    assert_eq!(vault(&host).erase_after(), None);
}

#[test]
fn hardware_pepper_is_required_and_its_failure_is_not_an_attempt() {
    let host = TestHost::new(9);
    host.world().pepper = PepperKind::Tpm2;
    create(&host).lock().unwrap();
    let mut v = vault(&host);
    unlock(&mut v, MAIN).unwrap().lock().unwrap();
    host.world().hardware_fails = true;
    for _ in 0..6 {
        let failed = VaultError::HardwareKey(HardwareKeyError::Failed);
        assert_eq!(unlock(&mut v, MAIN).unwrap_err(), failed);
    }
    host.world().hardware_fails = false;
    host.world().pepper = PepperKind::None;
    let gone = VaultError::HardwareKey(HardwareKeyError::Unavailable);
    assert_eq!(unlock(&mut v, MAIN).unwrap_err(), gone);
    assert_eq!(v.wait(), Duration::ZERO);
}

#[test]
fn binding_is_a_choice_and_never_a_silent_fallback() {
    let new = |host: &TestHost, bind| {
        let made = vault(host).create(&new_password(MAIN), params(), 1, bind, &mut |_| ());
        made.map(|open| open.lock().unwrap())
    };
    // Чипа немає.
    let host = TestHost::new(16);
    assert!(!vault(&host).can_bind());
    let unavailable = VaultError::HardwareKey(HardwareKeyError::Unavailable);
    assert_eq!(new(&host, true).unwrap_err(), unavailable);
    assert_eq!(vault(&host).exists(), Ok(false));
    // Чип є, та людина його не схотіла: далі він сховищу байдужий.
    let [_, host] = both_kinds(16);
    assert!(vault(&host).can_bind());
    new(&host, false).unwrap();
    assert!(host.world().seeds.is_none());
    assert_eq!(vault(&host).pepper(), Ok(PepperKind::None));
    host.world().hardware_fails = true;
    unlock(&mut vault(&host), MAIN).unwrap().lock().unwrap();
    // Місця в чипі немає чи він мовчить — сховища теж немає.
    for (full, error) in [
        (true, HardwareKeyError::Full),
        (false, HardwareKeyError::Failed),
    ] {
        let [_, host] = both_kinds(16);
        host.world().chip.full = full;
        host.world().hardware_fails = !full;
        assert_eq!(
            new(&host, true).unwrap_err(),
            VaultError::HardwareKey(error)
        );
        assert_eq!(vault(&host).exists(), Ok(false));
        assert!(host.world().seeds.is_none());
    }
}

#[test]
fn places_in_the_chip_are_freed_only_without_a_vault() {
    let [_, host] = both_kinds(18);
    create(&host).lock().unwrap();
    assert_eq!(vault(&host).chip_places(), 1);
    assert_eq!(vault(&host).free_chip(1).unwrap_err(), VaultError::Exists);
    // Теку видалили руками.
    host.world().header = None;
    // Поки людина думала, місць стало інакше: згода була не на це.
    let failed = VaultError::HardwareKey(HardwareKeyError::Failed);
    assert_eq!(vault(&host).free_chip(2).unwrap_err(), failed);
    assert_eq!(vault(&host).chip_places(), 1);
    vault(&host).free_chip(1).unwrap();
    assert_eq!(vault(&host).chip_places(), 0);
}

#[test]
fn a_bound_vault_dies_with_its_chip() {
    let [_, host] = both_kinds(17);
    create(&host).lock().unwrap();
    assert_eq!(vault(&host).pepper(), Ok(PepperKind::Tpm2));
    // Копія диска на іншій машині: чип там є, але зерен у ньому немає.
    let copy = TestHost::of(host.world().clone());
    copy.world().seeds = None;
    let gone = VaultError::HardwareKey(HardwareKeyError::Gone);
    assert_eq!(unlock(&mut vault(&copy), MAIN).unwrap_err(), gone);
    assert!(vault(&copy).is_key_gone() && !vault(&host).is_key_gone());
    // Чип мовчить — ще не «забув»: стирати через таке не можна.
    copy.world().hardware_fails = true;
    assert!(!vault(&copy).is_key_gone());
    copy.world().hardware_fails = false;
    // Чужі зерна — це просто хибний пароль.
    let place = host.world().seeds.unwrap().0;
    copy.world().seeds = Some((place, [3; SEEDS_LEN]));
    assert_eq!(unlock(&mut vault(&copy), MAIN).unwrap_err(), WRONG);
    unlock(&mut vault(&host), MAIN).unwrap().lock().unwrap();
}

/// Друга сесія на тому самому контейнері затерла б блоки першої.
#[test]
fn only_one_profile_is_open_at_a_time() {
    let host = TestHost::new(13);
    let mut v = vault(&host);
    let open = v
        .create(&new_password(MAIN), params(), 1, false, &mut |_| ())
        .unwrap();
    assert_eq!(unlock(&mut v, MAIN).unwrap_err(), VaultError::AlreadyOpen);
    open.lock().unwrap();
    let open = unlock(&mut v, MAIN).unwrap();
    assert_eq!(unlock(&mut v, MAIN).unwrap_err(), VaultError::AlreadyOpen);
    drop(open);
    unlock(&mut v, MAIN).unwrap().lock().unwrap();
}

/// Вид перцю, який назвав викликач, сховище звіряє зі своїм.
#[test]
fn short_password_needs_this_vaults_pepper() {
    let host = TestHost::new(14);
    let short = NewPassword::new(&crate::testhost::arena(), "пароль 8", PepperKind::Tpm2).unwrap();
    let too_short = VaultError::Password(crate::PasswordError::TooShort { min: 12 });
    let mut v = vault(&host);
    let result = v.create(&short, params(), 1, false, &mut |_| ());
    assert_eq!(result.unwrap_err(), too_short);
    let open = create(&host);
    let result = v.change_password(&open, &password(MAIN), &short);
    assert_eq!(result.unwrap_err(), too_short);
}

#[test]
fn new_vault_does_not_inherit_erasure() {
    let host = TestHost::new(15);
    let open = create(&host);
    vault(&host).set_erase_after(&open, Some(5), None).unwrap();
    drop(open);
    host.world().header = None;
    create(&host).lock().unwrap();
    let v = vault(&host);
    assert_eq!((v.erase_after(), v.erase_after_lost()), (None, false));
}

/// «Стерти після N» не зникає мовчки: збій читання файла не затирає, а зіпсований — видно.
#[test]
fn lost_erasure_setting_is_reported() {
    let host = TestHost::new(16);
    let open = create(&host);
    vault(&host).set_erase_after(&open, Some(5), None).unwrap();
    open.lock().unwrap();
    let file = host.world().attempts.clone();

    host.world().unreadable = Some(SmallFile::Attempts);
    let mut v = vault(&host);
    assert!(v.erase_after_lost());
    host.pass(30);
    assert_eq!(unlock(&mut v, OTHER).unwrap_err(), WRONG);
    assert_eq!(host.world().attempts, file);
    host.world().unreadable = None;
    host.pass(900);
    // Невдача, порахована без файла, не зникла, а чотири умовні стирання не наблизили.
    assert_eq!(unlock(&mut v, OTHER).unwrap_err(), WRONG);
    assert_eq!(host.world().attempts.as_ref().unwrap()[4], 2);
    assert_eq!((v.erase_after(), v.erase_after_lost()), (Some(5), false));

    host.world().attempts = Some(vec![9; ATTEMPTS_LEN]);
    let mut v = vault(&host);
    host.pass(30);
    let open = unlock(&mut v, MAIN).unwrap();
    assert!(v.erase_after_lost());
    v.set_erase_after(&open, Some(5), None).unwrap();
    assert!(!v.erase_after_lost());
}

/// Контейнер без бази поруч із заголовком — підміна: нова база замість старої не з'явиться.
#[test]
fn empty_volume_behind_a_slot_is_a_rollback() {
    let host = TestHost::new(10);
    create(&host).lock().unwrap();
    let mut v = vault(&host);
    let (mk, seed) = {
        let checked = v.check(&password(MAIN)).unwrap();
        let SlotRecord::Profile(p) = parse_record(checked.record.expose()).unwrap() else {
            panic!("not a profile")
        };
        (*p.mk, *p.cont_seed)
    };
    host.remove_container().unwrap();
    host.create_container(&mut |_| Ok(())).unwrap();
    let keyring = v.new_keyring().unwrap();
    let session = v.session(&seed, Lane::MAIN).unwrap();
    session.allow_alloc().unwrap();
    session.create_volume(&mk, keyring.expose()).unwrap();
    session.close().unwrap();
    assert_eq!(unlock(&mut v, MAIN).unwrap_err(), VaultError::RolledBack);
    host.remove_container().unwrap();
    assert_eq!(unlock(&mut v, MAIN).unwrap_err(), VaultError::Damaged);
}

#[test]
fn plugin_spaces() {
    let host = TestHost::new(11);
    let mut open = create(&host);
    let mut rng = Rng(1);
    let first = open.add_plugin_space(&mut rng).unwrap();
    let second = open.add_plugin_space(&mut rng).unwrap();
    let ids = |open: &mut Unlocked<Disk>| {
        let (_, keys) = open.parts().unwrap();
        keys.ids(KeyKind::PLUGIN).collect::<Vec<_>>()
    };
    let both = ids(&mut open);
    assert_eq!(both.len(), 2);
    assert!(both.iter().all(|id| *id > 1000), "ids look like a counter");
    {
        let (db, keys) = open.parts().unwrap();
        let store = db.namespace(first, &keys).unwrap();
        store.put(b"a", b"b", &mut Rng(3)).unwrap();
    }
    for id in both
        .iter()
        .filter(|id| Namespace::new(KeyKind::PLUGIN, **id) == Some(first))
    {
        open.remove_plugin_space(*id).unwrap();
    }
    assert_eq!(ids(&mut open).len(), 1);
    assert!(
        open.database()
            .namespace_ids(KeyKind::PLUGIN)
            .unwrap()
            .is_empty()
    );
    open.lock().unwrap();
    let mut open = unlock(&mut vault(&host), MAIN).unwrap();
    let left = ids(&mut open);
    assert_eq!(Namespace::new(KeyKind::PLUGIN, left[0]), Some(second));
}

/// Вихід з акаунта — криптографічне стирання: ключа його простору немає ні в keyring, ні в базі.
#[test]
fn account_spaces_come_and_go() {
    let host = TestHost::new(18);
    let mut open = create(&host);
    let mut rng = Rng(2);
    open.add_plugin_space(&mut rng).unwrap();
    assert_eq!(open.accounts().spaces().unwrap(), []);
    let account = open.accounts().add(&mut rng).unwrap();
    assert_eq!(account.kind(), KeyKind::AUTH);
    {
        let (db, keys) = open.parts().unwrap();
        let store = db.namespace(account, &keys).unwrap();
        store.put(b"key", b"value", &mut Rng(3)).unwrap();
    }
    let listed = [Change::State(SyncState {
        pts: 1,
        qts: 1,
        date: 1,
        seq: 1,
    })];
    // Чати акаунта, вихід з якого обірвався: ключа його простору вже немає.
    let stray = account.id() ^ 1;
    for space in [account.id(), stray] {
        open.chats(space).apply(1, &listed).unwrap();
    }
    open.lock().unwrap();
    let mut open = unlock(&mut vault(&host), MAIN).unwrap();
    assert_eq!(open.accounts().spaces().unwrap(), [account]);
    open.accounts().drop_stray_chats().unwrap();
    assert_eq!(open.database().chat_spaces().unwrap(), [account.id()]);
    open.accounts().remove(account.id()).unwrap();
    assert_eq!(open.accounts().spaces().unwrap(), []);
    assert!(open.database().chat_spaces().unwrap().is_empty());
    assert!(
        open.database()
            .namespace_ids(KeyKind::AUTH)
            .unwrap()
            .is_empty()
    );
    let (_, keys) = open.parts().unwrap();
    assert_eq!(keys.ids(KeyKind::PLUGIN).count(), 1);
}

#[test]
fn failed_key_change_leaves_the_keys() {
    let host = TestHost::new(12);
    let mut open = create(&host);
    let result: Result<(), _> = open.update_keys(|keys| {
        keys.remove(KeyKind::PREFS, 0);
        Err(VaultError::Damaged)
    });
    assert_eq!(result.unwrap_err(), VaultError::Damaged);
    put(&mut open, b"still", b"works");
}

/// Живлення зникає на кожному кроці `act`; `check` бачить світ після перезапуску — і коли
/// несинхронізоване дійшло, і коли ні. Кроки незалежні, тож ідуть кількома потоками, а самі такі
/// тести — по одному: кожен потік тримає арени, а заблокованої пам'яті лише 8 МіБ (`AUDIT.md` S11).
fn every_crash(
    world: &World,
    act: &(dyn Fn(&TestHost) + Sync),
    check: &(dyn Fn(&TestHost, usize) + Sync),
) {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let dry = TestHost::of(world.clone());
    let before = dry.world().steps;
    act(&dry);
    let steps = dry.world().steps - before;
    assert!(steps > 0);
    let workers =
        std::thread::available_parallelism().map_or(1, |n| n.get().min(MAX_CRASH_WORKERS));
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                share_arena();
                loop {
                    let step = next.fetch_add(1, Ordering::Relaxed);
                    if step > steps {
                        break;
                    }
                    let host = TestHost::of(world.clone());
                    host.world().fail_at = Some(before + step);
                    act(&host);
                    let after = host.world().clone();
                    for keep in [false, true] {
                        let host = TestHost::of(after.clone());
                        host.world().reboot(keep);
                        check(&host, step);
                    }
                }
            });
        }
    });
}

#[test]
fn power_loss_during_creation_leaves_all_or_nothing() {
    for (host, bind) in both_kinds(20).into_iter().zip([false, true]) {
        let world = host.world().clone();
        every_crash(
            &world,
            &|host| {
                let _ = vault(host).create(&new_password(MAIN), params(), 1, bind, &mut |_| ());
            },
            &|host, step| {
                let mut v = vault(host);
                let open = if v.exists().unwrap() {
                    unlock(&mut v, MAIN)
                } else {
                    v.create(&new_password(MAIN), params(), 1, bind, &mut |_| ())
                };
                open.unwrap_or_else(|e| panic!("step {step}: {e:?}"))
                    .lock()
                    .unwrap();
            },
        );
    }
}

#[test]
fn power_loss_during_password_change_leaves_one_password() {
    let host = TestHost::new(21);
    create(&host).lock().unwrap();
    let world = host.world().clone();
    every_crash(
        &world,
        &|host| {
            let mut v = vault(host);
            if let Ok(open) = unlock(&mut v, MAIN) {
                let _ = v.change_password(&open, &password(MAIN), &new_password(OTHER));
            }
        },
        &|host, step| {
            let mut v = vault(host);
            let opened: Vec<bool> = [MAIN, OTHER]
                .iter()
                .map(|input| unlock(&mut v, input).is_ok())
                .collect();
            assert!(opened[0] != opened[1], "step {step}: {opened:?}");
        },
    );
}

#[test]
fn power_loss_during_unlock_and_work_keeps_the_profile() {
    let host = TestHost::new(22);
    let mut open = create(&host);
    put(&mut open, b"old", b"1");
    open.lock().unwrap();
    let world = host.world().clone();
    every_crash(
        &world,
        &|host| {
            let mut v = vault(host);
            let Ok(mut open) = unlock(&mut v, MAIN) else {
                return;
            };
            let _ = open.add_plugin_space(&mut Rng(4));
            let _ = open.lock();
        },
        &|host, step| {
            let mut open =
                unlock(&mut vault(host), MAIN).unwrap_or_else(|e| panic!("step {step}: {e:?}"));
            assert_eq!(get(&mut open, b"old").unwrap(), b"1");
            open.lock().unwrap();
        },
    );
}

/// Після блокування в пам'яті процесу немає ні пароля, ні значення з бази. Ключів тут не
/// видно й до блокування: вони в арені, а `K_db` стирає SQLCipher (`kg-store`).
#[cfg(target_os = "linux")]
#[test]
fn memory_canary_after_lock() {
    const MASK: u8 = 0x5a;
    let secret = |tag: &str| {
        let mut text = String::from("KGV-");
        text.push_str(tag);
        text.push_str("-e\u{301}-7c1d90");
        text
    };
    let masked = |text: &str| -> Vec<u8> { text.bytes().map(|b| b ^ MASK).collect() };
    let host = TestHost::new(30);
    let keep = crate::testhost::arena();
    let patterns = {
        let typed = secret("password");
        let value = secret("value");
        let mut v = Vault::new(host.clone(), keep.clone());
        let new = NewPassword::new(&keep, &typed, PepperKind::None).unwrap();
        let patterns = [
            masked(&typed),
            new.get().expose().iter().map(|b| b ^ MASK).collect(),
            masked(&value),
        ];
        let mut open = v.create(&new, params(), 1, false, &mut |_| ()).unwrap();
        put(&mut open, b"canary", value.as_bytes());
        open.lock().unwrap();
        let checked = v.check(&Password::new(&keep, &typed).unwrap()).unwrap();
        let mut open = v.open(checked).unwrap().profile.unwrap();
        assert_eq!(get(&mut open, b"canary").unwrap(), value.as_bytes());
        open.lock().unwrap();
        // Контроль: те, що живе, пошук бачить.
        assert!(!crate::testhost::memory_hits(&patterns[0], MASK).is_empty());
        patterns
    };
    assert_eq!(keep.in_use(), 0);
    for (n, pattern) in patterns.iter().enumerate() {
        let hits = crate::testhost::memory_hits(pattern, MASK);
        assert!(hits.is_empty(), "pattern {n} is still in memory: {hits:#?}");
    }
}

mod inbox;
mod profiles;
mod secrets;
