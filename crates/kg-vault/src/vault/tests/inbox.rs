//! Скринька: що вміє заблоковане ядро і хто забирає в нього це право.

use kg_store::Letter;
use kg_store::chats::SecretNews;

use super::*;

const SPACE: u32 = 7;
const DURESS: &str = "пароль під примусом";
const HIDDEN: &str = "прихований пароль";

fn letter(qts: i32) -> Letter {
    let news = SecretNews::Letter(vec![0x5a; 200]);
    Letter { qts, news }
}

/// Кожен акаунт має свою щілину: лист одного не лягає в скриньку іншого, а закрита одна іншої не
/// закриває.
#[test]
fn every_account_has_its_own_slit() {
    const SECOND: u32 = 8;
    const LATE: u32 = 9;
    let host = TestHost::new(73);
    let own = crate::testhost::arena();
    let mut v = vault(&host);
    let mut open = create(&host);
    for space in [SPACE, SECOND] {
        assert_eq!(open.make_inbox(space, &mut Rng(5)), Ok(true));
    }
    // У третього скриньки немає: решті це не заважає.
    v.lock(open, &[SPACE, LATE, SECOND], &own).unwrap();
    assert!([SPACE, SECOND].iter().all(|space| v.has_slit(*space)) && !v.has_slit(LATE));
    v.put_letters(SPACE, &[letter(1)]).unwrap();
    v.put_letters(SECOND, &[letter(2)]).unwrap();
    v.close_slit(SPACE);
    assert!(v.put_letters(SPACE, &[letter(3)]).is_err());
    v.put_letters(SECOND, &[letter(4)]).unwrap();

    let open = unlock(&mut v, MAIN).unwrap();
    assert_eq!(own.in_use(), 0);
    assert!(open.letters(SPACE).unwrap().0 == [letter(1)]);
    assert!(open.letters(SECOND).unwrap().0 == [letter(2), letter(4)]);
}

/// Заблоковане сховище, яке слухає.
fn listening(host: &TestHost, own: &Arena) -> Vault<TestHost> {
    let mut v = vault(host);
    let mut open = create(host);
    assert_eq!(open.make_inbox(SPACE, &mut Rng(5)), Ok(true));
    v.lock(open, &[SPACE], own).unwrap();
    assert!(v.has_slit(SPACE));
    v
}

#[test]
fn letters_put_while_locked_are_read_after_unlocking_and_then_gone() {
    let host = TestHost::new(70);
    let own = crate::testhost::arena();
    let mut v = listening(&host, &own);
    // Арена сховища після блокування порожня: інакше ядро перезапускає себе (S47).
    assert_eq!(v.arena.in_use(), 0);
    v.put_letters(SPACE, &[letter(1), letter(2)]).unwrap();
    // Чужа спроба увійти листам не заважає.
    assert_eq!(unlock(&mut v, OTHER).unwrap_err(), WRONG);
    v.put_letters(SPACE, &[letter(3)]).unwrap();
    let old = host.world().clone();

    let mut open = unlock(&mut v, MAIN).unwrap();
    assert!(!v.has_slit(SPACE) && own.in_use() == 0);
    let closed = VaultError::Store(StoreError::Container(ContainerError::NotReady));
    assert_eq!(v.put_letters(SPACE, &[letter(4)]), Err(closed));
    let (letters, used) = open.letters(SPACE).unwrap();
    assert!(letters == [letter(1), letter(2), letter(3)] && used == 2);
    open.empty_inbox(SPACE, used, &mut Rng(6)).unwrap();
    assert!(open.letters(SPACE).unwrap().0.is_empty());

    // Новий ключ старої скриньки вже не відкриє, хоч би звідки взяли її блоки.
    let secret = open.inbox_secret(SPACE).unwrap().unwrap();
    let before = TestHost::of(old);
    let then = unlock(&mut vault(&before), MAIN).unwrap();
    let theirs = then.inbox_secret(SPACE).unwrap().unwrap();
    assert!(secret.expose() != theirs.expose());
    let read = then.own.db.letters(SPACE, secret.expose(), &then.arena);
    assert!(read.unwrap().0.is_empty());
    then.lock().unwrap();

    open.accounts().remove(SPACE).unwrap();
    assert!(open.inbox_secret(SPACE).unwrap().is_none());
    v.lock(open, &[SPACE], &own).unwrap();
    assert!(!v.has_slit(SPACE));
}

#[test]
fn a_hidden_profile_leaves_nothing_behind() {
    let host = TestHost::new(71);
    let own = crate::testhost::arena();
    let mut v = vault(&host);
    let open = create(&host);
    v.create_hidden(&open, &password(MAIN), &new_password(HIDDEN))
        .unwrap();
    open.lock().unwrap();
    let mut hidden = unlock(&mut v, HIDDEN).unwrap();
    assert_eq!(hidden.make_inbox(SPACE, &mut Rng(5)), Ok(false));
    v.lock(hidden, &[SPACE], &own).unwrap();
    assert!(!v.has_slit(SPACE) && own.in_use() == 0);
}

/// Примус стирає основного, а його блоки роздає резервному: писати туди вже не можна.
#[test]
fn duress_and_erasure_take_the_slit_away() {
    let host = TestHost::new(72);
    let own = crate::testhost::arena();
    let mut v = vault(&host);
    let mut open = create(&host);
    v.create_reserve(&mut open, &password(MAIN)).unwrap();
    let (main, new) = (password(MAIN), new_password(DURESS));
    v.add_duress(&mut open, &main, &new, ServerActions::NONE)
        .unwrap();
    open.make_inbox(SPACE, &mut Rng(5)).unwrap();
    v.lock(open, &[SPACE], &own).unwrap();
    v.put_letters(SPACE, &[letter(1)]).unwrap();
    let reserve = unlock(&mut v, DURESS).unwrap();
    assert!(!v.has_slit(SPACE) && v.put_letters(SPACE, &[letter(2)]).is_err());
    assert!(reserve.letters(SPACE).unwrap().0.is_empty());
    reserve.lock().unwrap();

    let host = TestHost::new(73);
    let mut v = listening(&host, &own);
    v.erase_all().unwrap();
    assert!(!v.has_slit(SPACE) && own.in_use() == 0);
}

/// Стерте таймером не повертає й скринька: її ключ забув чип (інваріант 16б).
#[test]
fn an_old_copy_of_the_disk_does_not_open_read_letters() {
    let host = TestHost::new(74);
    host.world().chip.exists = true;
    let own = crate::testhost::arena();
    let mut v = listening(&host, &own);
    v.put_letters(SPACE, &[letter(1)]).unwrap();
    let old = host.world().clone();
    let mut open = unlock(&mut v, MAIN).unwrap();
    let (letters, used) = open.letters(SPACE).unwrap();
    assert!(letters == [letter(1)]);
    open.empty_inbox(SPACE, used, &mut Rng(6)).unwrap();
    assert_eq!(v.burn_secrets(&mut open), Ok(true));
    open.lock().unwrap();

    // Копія з пам'яттю чипа, якою вона була, відкривається: перевіряємо саме чип.
    for (chip, readable) in [(old.chip.clone(), 1), (host.world().chip.clone(), 0)] {
        let before = TestHost::of(old.clone());
        before.world().chip = chip;
        let then = unlock(&mut vault(&before), MAIN).unwrap();
        assert_eq!(then.letters(SPACE).unwrap().0.len(), readable);
        then.lock().unwrap();
    }
}

/// Чип мовчить — листи чекають у скриньці, а нових заблоковане ядро не бере.
#[test]
fn a_silent_chip_keeps_the_letters_for_later() {
    let host = TestHost::new(75);
    host.world().chip.exists = true;
    let own = crate::testhost::arena();
    let mut v = listening(&host, &own);
    v.put_letters(SPACE, &[letter(1)]).unwrap();
    host.world().chip.exists = false;
    let mut open = unlock(&mut v, MAIN).unwrap();
    assert_eq!(open.make_inbox(SPACE, &mut Rng(5)), Ok(false));
    assert_eq!(open.letters(SPACE).unwrap().1, 0);
    v.lock(open, &[SPACE], &own).unwrap();
    assert!(!v.has_slit(SPACE));
    host.world().chip.exists = true;
    let open = unlock(&mut v, MAIN).unwrap();
    assert!(open.letters(SPACE).unwrap().0 == [letter(1)]);

    // Імпорт не вдався: нове лягає за непрочитаним.
    v.lock(open, &[SPACE], &own).unwrap();
    v.put_letters(SPACE, &[letter(2)]).unwrap();
    let open = unlock(&mut v, MAIN).unwrap();
    assert!(open.letters(SPACE).unwrap().0 == [letter(1), letter(2)]);
    open.lock().unwrap();
}
