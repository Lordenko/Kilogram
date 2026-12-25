//! Ключі секретних чатів: чип, його мовчання й збій живлення посеред заміни.

use kg_store::chats::{SecretChat, SecretMessage, Shelf, secret_number};

use super::*;
use crate::testhost::Chip;
use kg_platform::CELLS;

const SPACE: u32 = 7;
const DURESS: &str = "пароль під примусом";
const HIDDEN: &str = "прихований пароль";

fn chat() -> i64 {
    secret_number(5)
}

fn with_chip(seed: u64) -> TestHost {
    let host = TestHost::new(seed);
    host.world().chip.exists = true;
    host
}

/// Чат, у якому два повідомлення: із таймером і без.
fn fill(open: &mut Unlocked<Disk>) {
    let new = SecretChat {
        chat: chat(),
        hash: 1,
        user: 42,
        own: true,
        stage: 1,
        timer: 0,
        date: 1,
        print: Vec::new(),
    };
    let message = |random, timer, text: &str| SecretMessage {
        chat: chat(),
        random,
        date: 1,
        out: true,
        timer,
        content: 0,
        text: text.to_owned(),
        marks: Vec::new(),
        detail: String::new(),
        reply: None,
        flags: 0,
        file: None,
    };
    let mut chats = open.chats(SPACE);
    chats
        .with_secrets(&mut Rng(3), |s| {
            s.create(&new, 5, b"state")?;
            s.add(&message(1, 30, "timer"))?;
            s.add(&message(2, 0, "plain"))
        })
        .unwrap();
}

fn texts(open: &mut Unlocked<Disk>) -> Vec<String> {
    let history = open
        .chats(SPACE)
        .older(chat().into(), None, 50, false)
        .unwrap();
    history.messages.into_iter().map(|m| m.text).collect()
}

fn erase_first(open: &mut Unlocked<Disk>) {
    let mut chats = open.chats(SPACE);
    chats
        .with_secrets(&mut Rng(4), |s| s.delete(chat(), &[1]))
        .unwrap();
}

fn cells(host: &TestHost) -> Vec<u8> {
    host.world().chip.cells.clone().unwrap().2
}

#[test]
fn an_old_copy_of_the_disk_does_not_open_erased_messages() {
    let host = with_chip(60);
    let mut open = create(&host);
    assert_eq!(open.secret_keys(), SecretKeys::Hard);
    fill(&mut open);
    open.lock().unwrap();
    let old = host.world().clone();

    let mut v = vault(&host);
    let mut open = unlock(&mut v, MAIN).unwrap();
    assert_eq!(v.burn_secrets(&mut open), Ok(false));
    erase_first(&mut open);
    assert_eq!(v.burn_secrets(&mut open), Ok(true));
    assert_eq!(v.burn_secrets(&mut open), Ok(false));
    assert_eq!(texts(&mut open), ["plain"]);
    open.lock().unwrap();
    let chip = host.world().chip.clone();

    // Старий диск і пароль у нападника є, а старого значення чипа — ні.
    let stolen = TestHost::of(old.clone());
    stolen.world().chip = chip;
    let mut open = unlock(&mut vault(&stolen), MAIN).unwrap();
    assert!(open.secrets_lost() && texts(&mut open).is_empty());
    // Перевірка самої перевірки: зі старим чипом усе було б на місці.
    let mut open = unlock(&mut vault(&TestHost::of(old)), MAIN).unwrap();
    assert!(!open.secrets_lost());
    assert_eq!(texts(&mut open), ["timer", "plain"]);
}

#[test]
fn without_a_chip_the_keyring_holds_the_ring_and_a_chip_takes_over() {
    let host = TestHost::new(61);
    let mut open = create(&host);
    assert_eq!(open.secret_keys(), SecretKeys::Soft);
    fill(&mut open);
    let mut v = vault(&host);
    erase_first(&mut open);
    assert_eq!(v.burn_secrets(&mut open), Ok(true));
    open.lock().unwrap();
    for chip in [false, true, true] {
        host.world().chip.exists = chip;
        let mut open = unlock(&mut v, MAIN).unwrap();
        assert_eq!(open.secret_keys() == SecretKeys::Hard, chip);
        assert_eq!(texts(&mut open), ["plain"]);
        open.lock().unwrap();
    }
}

#[test]
fn a_silent_chip_hides_secret_chats_and_loses_nothing() {
    let host = with_chip(62);
    let mut open = create(&host);
    fill(&mut open);
    open.lock().unwrap();
    let mut v = vault(&host);
    host.world().chip.exists = false;
    let mut open = unlock(&mut v, MAIN).unwrap();
    assert_eq!(open.secret_keys(), SecretKeys::Silent);
    let list = open.chats(SPACE).list(Shelf::All, 0, 5, 0);
    assert!(!open.secrets_lost() && list.is_ok());
    assert_eq!(v.burn_secrets(&mut open), Ok(false));
    open.lock().unwrap();
    host.world().chip.exists = true;
    let mut open = unlock(&mut v, MAIN).unwrap();
    assert_eq!(texts(&mut open), ["timer", "plain"]);

    // Чип читається, але не пише: стирання чекає, а чат працює.
    host.world().chip.stuck = true;
    erase_first(&mut open);
    for _ in 0..2 {
        let refused = v.burn_secrets(&mut open);
        assert_eq!(refused, Err(VaultError::Chip(CellsError::Failed)));
        assert_eq!(texts(&mut open), ["plain"]);
    }
    host.world().chip.stuck = false;
    assert_eq!(v.burn_secrets(&mut open), Ok(true));
    assert_eq!(texts(&mut open), ["plain"]);
}

#[test]
fn a_cleared_chip_is_a_loss_that_is_told() {
    let host = with_chip(63);
    let mut open = create(&host);
    fill(&mut open);
    open.lock().unwrap();
    host.world().chip = Chip {
        exists: true,
        ..Chip::default()
    };
    let mut v = vault(&host);
    let mut open = unlock(&mut v, MAIN).unwrap();
    assert!(open.secrets_lost() && texts(&mut open).is_empty());
    assert_eq!(open.secret_keys(), SecretKeys::Hard);
    open.lock().unwrap();
    // Втрачати вже нічого.
    assert!(!unlock(&mut v, MAIN).unwrap().secrets_lost());
}

#[test]
fn a_full_chip_is_no_chip_and_takes_over_when_there_is_room() {
    let host = with_chip(65);
    host.world().chip.full = true;
    let mut open = create(&host);
    assert_eq!(open.secret_keys(), SecretKeys::Soft);
    fill(&mut open);
    open.lock().unwrap();
    host.world().chip.full = false;
    let mut v = vault(&host);
    let mut open = unlock(&mut v, MAIN).unwrap();
    assert_eq!(open.secret_keys(), SecretKeys::Hard);
    assert_eq!(texts(&mut open), ["timer", "plain"]);
    open.lock().unwrap();

    // Наше стерла чужа програма, а місце зайняла: це втрата, а не вічне «чип мовчить».
    host.world().chip.cells = None;
    host.world().chip.full = true;
    let mut open = unlock(&mut v, MAIN).unwrap();
    assert!(open.secrets_lost() && texts(&mut open).is_empty());
    assert_eq!(open.secret_keys(), SecretKeys::Soft);
}

#[test]
fn power_loss_during_a_change_loses_no_message() {
    for chip in [true, false] {
        let host = TestHost::new(64);
        host.world().chip.exists = chip;
        let mut open = create(&host);
        fill(&mut open);
        erase_first(&mut open);
        open.lock().unwrap();
        let world = host.world().clone();
        every_crash(
            &world,
            &|host| {
                let mut v = vault(host);
                if let Ok(mut open) = unlock(&mut v, MAIN) {
                    let _ = v.burn_secrets(&mut open);
                }
            },
            &|host, step| {
                let mut v = vault(host);
                let mut open = unlock(&mut v, MAIN).unwrap();
                assert!(!open.secrets_lost(), "step {step}");
                assert_eq!(texts(&mut open), ["plain"], "step {step}");
                v.burn_secrets(&mut open).unwrap();
                assert_eq!(texts(&mut open), ["plain"], "step {step}");
            },
        );
    }
}

#[test]
fn every_profile_has_its_cell_and_the_chip_tells_no_number() {
    let host = with_chip(65);
    let mut open = create(&host);
    fill(&mut open);
    let mut v = vault(&host);
    v.create_hidden(&open, &password(MAIN), &new_password(HIDDEN))
        .unwrap();
    open.lock().unwrap();
    let before = cells(&host);
    let hidden = unlock(&mut v, HIDDEN).unwrap();
    assert_eq!(hidden.secret_keys(), SecretKeys::Hard);
    hidden.lock().unwrap();
    let after = cells(&host);
    // Довжина та сама, змінилась лише комірка глибини 1.
    assert_eq!(before.len(), after.len());
    let changed = |n: usize| before[n * 32..][..32] != after[n * 32..][..32];
    let changed: Vec<usize> = (0..CELLS).filter(|n| changed(*n)).collect();
    assert_eq!(changed, [1]);
    let mut open = unlock(&mut v, MAIN).unwrap();
    assert_eq!(texts(&mut open), ["timer", "plain"]);
}

#[test]
fn duress_and_erasure_forget_the_cells() {
    let host = with_chip(66);
    let mut open = create(&host);
    fill(&mut open);
    let mut v = vault(&host);
    v.create_reserve(&mut open, &password(MAIN)).unwrap();
    let (main, new) = (password(MAIN), new_password(DURESS));
    v.add_duress(&mut open, &main, &new, ServerActions::NONE)
        .unwrap();
    open.lock().unwrap();
    let before = cells(&host);
    let open = unlock(&mut v, DURESS).unwrap();
    // Від звичайного профілю не відрізняється: ключ у чипі, втрат немає.
    assert_eq!(open.secret_keys(), SecretKeys::Hard);
    assert!(!open.secrets_lost());
    open.lock().unwrap();
    let after = cells(&host);
    assert!((0..CELLS).all(|n| before[n * 32..][..32] != after[n * 32..][..32]));
    assert!(v.erase_all().unwrap().hardware_key);
    assert!(host.world().chip.cells.is_none());
}
