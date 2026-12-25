//! Резервний профіль, примус, приховані, стирання.

use super::*;

const DURESS: &str = "пароль під примусом";
const HIDDEN: &str = "прихований пароль";
const DEEPER: &str = "ще глибший пароль";

/// Основний із даними й резервним профілем, у якому теж є дані, і паролем-примусом.
fn with_reserve(host: &TestHost) -> Unlocked<Disk> {
    let mut v = vault(host);
    let mut open = create(host);
    put(&mut open, b"whose", b"main");
    v.create_reserve(&mut open, &password(MAIN)).unwrap();
    put_reserve(&mut open, b"whose", b"reserve");
    v.add_duress(
        &mut open,
        &password(MAIN),
        &new_password(DURESS),
        ServerActions::LOG_OUT,
    )
    .unwrap();
    open
}

fn put_reserve(open: &mut Unlocked<Disk>, name: &[u8], value: &[u8]) {
    let (db, keys) = open.reserve_parts().unwrap().unwrap();
    let prefs = Namespace::new(KeyKind::PREFS, 0).unwrap();
    let store = db.namespace(prefs, &keys).unwrap();
    store.put(name, value, &mut Rng(9)).unwrap();
}

fn enter(v: &mut Vault<TestHost>, input: &str) -> Result<Opened<Disk>, VaultError> {
    let checked = v.check(&password(input))?;
    v.open(checked)
}

/// Чи відкривається том основного з таким MK.
fn main_volume_opens(host: &TestHost, mk: &[u8; 32], seed: &[u8; 32]) -> bool {
    let v = vault(host);
    let session = v.session(seed, Lane::MAIN).unwrap();
    session.open_volume(mk, &mut [0; KEYRING_BODY_LEN]).is_ok()
}

#[test]
fn reserve_is_a_second_account_of_the_main_profile() {
    let [_, host] = both_kinds(40);
    let mut open = with_reserve(&host);
    let mut v = vault(&host);
    let again = v.create_reserve(&mut open, &password(MAIN));
    assert_eq!(again.unwrap_err(), VaultError::ReserveExists);
    open.lock().unwrap();
    let mut open = unlock(&mut v, MAIN).unwrap();
    assert!(open.reserve().is_some() && !open.reserve_lost() && !open.is_hidden());
    assert_eq!(get(&mut open, b"whose").unwrap(), b"main");
    let (db, keys) = open.reserve_parts().unwrap().unwrap();
    let prefs = Namespace::new(KeyKind::PREFS, 0).unwrap();
    let store = db.namespace(prefs, &keys).unwrap();
    assert_eq!(store.get(b"whose").unwrap().unwrap().value(), b"reserve");
}

#[test]
fn duress_opens_the_reserve_and_the_main_profile_is_gone() {
    let [_, host] = both_kinds(41);
    let open = with_reserve(&host);
    vault(&host)
        .create_hidden(&open, &password(MAIN), &new_password(HIDDEN))
        .unwrap();
    let (mk, seed) = (*open.mk.expose(), *open.cont_seed.expose());
    open.lock().unwrap();
    assert!(main_volume_opens(&host, &mk, &seed));

    let mut v = vault(&host);
    let opened = enter(&mut v, DURESS).unwrap();
    assert!(opened.server.contains(ServerActions::LOG_OUT));
    assert!(!opened.server.contains(ServerActions::END_OTHER_SESSIONS));
    let mut open = opened.profile.unwrap();
    // Від звичайного основного профілю не відрізняється.
    assert!(open.reserve().is_none() && !open.reserve_lost() && !open.is_hidden());
    assert_eq!(get(&mut open, b"whose").unwrap(), b"reserve");
    let (_, keys) = open.parts().unwrap();
    assert!(keys.get(KeyKind::MAIN_ANCHORS, 0).is_none());
    put(&mut open, b"after", b"duress");
    open.lock().unwrap();

    assert!(!main_volume_opens(&host, &mk, &seed));
    for gone in [MAIN, HIDDEN] {
        assert_eq!(enter(&mut v, gone).unwrap_err(), WRONG);
    }
    // Далі це звичайний пароль: дій уже немає, а резервний можна завести новий.
    let opened = enter(&mut v, DURESS).unwrap();
    assert!(opened.server.is_empty());
    assert_eq!(opened.failed_before, 2);
    let mut open = opened.profile.unwrap();
    assert_eq!(get(&mut open, b"after").unwrap(), b"duress");
    v.create_reserve(&mut open, &password(DURESS)).unwrap();
    open.lock().unwrap();
}

/// Чип, який відмовив саме під час примусу, не має сказати цього написом: екран був би не такий,
/// як за звичайного пароля. А забути старий ключ мусить за першої ж нагоди (`AUDIT.md` S170).
#[test]
fn a_chip_that_forgets_badly_does_not_reveal_duress() {
    let [_, host] = both_kinds(51);
    with_reserve(&host).lock().unwrap();
    let before = host.world().seeds.unwrap();
    host.world().forget_fails = true;
    let mut after = None;
    let mut v = vault(&host);
    enter(&mut v, DURESS)
        .unwrap()
        .profile
        .unwrap()
        .lock()
        .unwrap();
    assert_eq!(host.world().seeds.unwrap(), before);
    for (fails, forgotten) in [(true, false), (false, true), (false, true)] {
        host.world().forget_fails = fails;
        let mut open = enter(&mut v, DURESS).unwrap().profile.unwrap();
        let (_, keys) = open.parts().unwrap();
        assert_eq!(keys.get(KeyKind::SPARE_KEY, 0).is_none(), forgotten);
        open.lock().unwrap();
        let (_, now) = host.world().seeds.unwrap();
        // Змінилось зерно лише одного з двох ключів — і один раз.
        let same = now
            .chunks(SEED_LEN)
            .zip(before.1.chunks(SEED_LEN))
            .filter(|(now, old)| now == old);
        assert_eq!(same.count(), if forgotten { 1 } else { 2 });
        if forgotten {
            let last = *after.get_or_insert(now);
            assert_eq!(last, now);
        }
    }
}

#[test]
fn duress_without_a_reserve_erases_everything() {
    let [_, host] = both_kinds(42);
    let mut v = vault(&host);
    let mut open = create(&host);
    let both = ServerActions::LOG_OUT.with(ServerActions::END_OTHER_SESSIONS);
    v.add_duress(&mut open, &password(MAIN), &new_password(DURESS), both)
        .unwrap();
    // Старий пароль-примус про резервний не знав би, тож спершу його прибирають.
    let refused = v.create_reserve(&mut open, &password(MAIN));
    assert_eq!(refused.unwrap_err(), VaultError::DuressExists);
    open.lock().unwrap();
    let opened = enter(&mut v, DURESS).unwrap();
    assert!(opened.profile.is_none() && !opened.erase_failed && opened.server == both);
    let world = host.world().clone();
    assert!(world.header.is_none() && world.attempts.is_none() && world.container.is_none());
    assert!(world.seeds.is_none());
    // Як щойно встановлений.
    assert_eq!(v.exists(), Ok(false));
    create(&host).lock().unwrap();
}

#[test]
fn damaged_reserve_means_full_erasure_but_not_a_lost_main() {
    let host = TestHost::new(43);
    let open = with_reserve(&host);
    let mut v = vault(&host);
    let reserve = {
        let keyring = &open.own.keyring;
        let mut body = *keyring.expose();
        let keys = KeyringBody::parse(&mut body).unwrap();
        *keys.get(KeyKind::RESERVE_MK, 0).unwrap()
    };
    let seed = *open.cont_seed.expose();
    open.lock().unwrap();
    {
        let session = v.session(&seed, Lane::MAIN).unwrap();
        let spots = kg_crypto::anchors(&reserve, Lane::MAIN).unwrap();
        session.erase_foreign_anchors(&spots).unwrap();
        session.close().unwrap();
    }
    let mut open = unlock(&mut v, MAIN).unwrap();
    assert!(open.reserve().is_none() && open.reserve_lost());
    assert_eq!(get(&mut open, b"whose").unwrap(), b"main");
    open.lock().unwrap();
    assert!(enter(&mut v, DURESS).unwrap().profile.is_none());
    assert_eq!(v.exists(), Ok(false));
}

#[test]
fn duress_passwords_fill_the_main_region_and_go_together() {
    let host = TestHost::new(44);
    let mut v = vault(&host);
    let mut open = create(&host);
    for n in 0..7 {
        let new = new_password(&format!("{DURESS} {n}"));
        v.add_duress(&mut open, &password(MAIN), &new, ServerActions::NONE)
            .unwrap();
        let again = v.add_duress(&mut open, &password(MAIN), &new, ServerActions::NONE);
        let expected = if n == 6 {
            VaultError::NoFreeSlot
        } else {
            VaultError::PasswordInUse
        };
        assert_eq!(again.unwrap_err(), expected);
    }
    // Зміна пароля не губить слотів примусу.
    v.change_password(&open, &password(MAIN), &new_password(OTHER))
        .unwrap();
    let wrong = v.remove_duress(&mut open, &password(MAIN));
    assert_eq!(wrong.unwrap_err(), WRONG);
    v.remove_duress(&mut open, &password(OTHER)).unwrap();
    open.lock().unwrap();
    for n in [0, 6] {
        let gone = enter(&mut v, &format!("{DURESS} {n}"));
        assert_eq!(gone.unwrap_err(), WRONG);
    }
    let mut open = unlock(&mut v, OTHER).unwrap();
    v.create_reserve(&mut open, &password(OTHER)).unwrap();
}

#[test]
fn hidden_profiles_form_a_chain() {
    let host = TestHost::new(45);
    let mut v = vault(&host);
    let mut main = create(&host);
    put(&mut main, b"whose", b"main");
    let used = v.create_hidden(&main, &password(MAIN), &new_password(MAIN));
    assert_eq!(used.unwrap_err(), VaultError::PasswordInUse);
    // Без поточного пароля ланцюжка не знищити.
    let stranger = v.create_hidden(&main, &password(OTHER), &new_password(HIDDEN));
    assert_eq!(stranger.unwrap_err(), WRONG);
    v.create_hidden(&main, &password(MAIN), &new_password(HIDDEN))
        .unwrap();
    // Основний, що був відкритий під час створення, працює далі.
    put(&mut main, b"later", b"still");
    main.lock().unwrap();

    let checked = v.check(&password(HIDDEN)).unwrap();
    assert_eq!(checked.found(), Found::Hidden);
    let mut hidden = v.open(checked).unwrap().profile.unwrap();
    assert!(hidden.is_hidden());
    put(&mut hidden, b"whose", b"hidden");
    let current = password(HIDDEN);
    let new = new_password(DEEPER);
    let refused = [
        v.create_reserve(&mut hidden, &current).unwrap_err(),
        v.add_duress(&mut hidden, &current, &new, ServerActions::NONE)
            .unwrap_err(),
        v.remove_duress(&mut hidden, &current).unwrap_err(),
    ];
    assert_eq!(refused, [VaultError::NotMain; 3]);
    // Без пароля відмова та сама, що й в основному: хто тримає відкритий пристрій, з неї не
    // дізнається, що профіль прихований (`AUDIT.md` S160).
    let stranger = password("пароль ні від чого");
    let blind = [
        v.create_reserve(&mut hidden, &stranger).unwrap_err(),
        v.add_duress(&mut hidden, &stranger, &new, ServerActions::NONE)
            .unwrap_err(),
        v.remove_duress(&mut hidden, &stranger).unwrap_err(),
    ];
    assert_eq!(blind, [WRONG; 3]);
    // Предка він знає.
    let used = v.create_hidden(&hidden, &password(HIDDEN), &new_password(MAIN));
    assert_eq!(used.unwrap_err(), VaultError::PasswordInUse);
    v.create_hidden(&hidden, &password(HIDDEN), &new).unwrap();
    hidden.lock().unwrap();

    for (input, whose) in [
        (MAIN, Some(&b"main"[..])),
        (HIDDEN, Some(b"hidden")),
        (DEEPER, None),
    ] {
        let mut open = unlock(&mut v, input).unwrap();
        assert_eq!(get(&mut open, b"whose").as_deref(), whose, "{input}");
        open.lock().unwrap();
    }
    // Новий перший прихований стирає весь старий ланцюжок.
    let main = unlock(&mut v, MAIN).unwrap();
    v.create_hidden(&main, &password(MAIN), &new_password(OTHER))
        .unwrap();
    main.lock().unwrap();
    for gone in [HIDDEN, DEEPER] {
        assert_eq!(enter(&mut v, gone).unwrap_err(), WRONG);
    }
    let mut open = unlock(&mut v, OTHER).unwrap();
    assert_eq!(get(&mut open, b"whose"), None);
    open.lock().unwrap();
}

/// Блокування спиняє дію з паролем: заголовок лишається, яким був, а без зупинки та сама дія
/// проходить.
#[test]
fn halt_stops_a_password_action_before_it_writes() {
    let host = TestHost::new(48);
    let mut v = vault(&host);
    let mut open = create(&host);
    let before = host.world().header.clone();
    let halt = v.halt();
    halt.set(true);
    let (current, new) = (password(MAIN), new_password(DURESS));
    let stopped = [
        v.change_password(&open, &current, &new).unwrap_err(),
        v.add_duress(&mut open, &current, &new, ServerActions::NONE)
            .unwrap_err(),
        v.create_hidden(&open, &current, &new).unwrap_err(),
        v.create_reserve(&mut open, &current).unwrap_err(),
    ];
    assert_eq!(stopped, [VaultError::Interrupted; 4]);
    assert_eq!(host.world().header, before);
    assert!(open.reserve().is_none());
    halt.set(false);
    v.create_reserve(&mut open, &current).unwrap();
    v.add_duress(&mut open, &current, &new, ServerActions::NONE)
        .unwrap();
}

#[test]
fn hidden_chain_ends_at_eight() {
    let host = TestHost::new(46);
    let mut v = vault(&host);
    let mut open = create(&host);
    let mut current = MAIN.to_owned();
    for depth in 1..=8 {
        let input = format!("{HIDDEN} {depth}");
        v.create_hidden(&open, &password(&current), &new_password(&input))
            .unwrap();
        open.lock().unwrap();
        open = unlock(&mut v, &input).unwrap();
        current = input;
    }
    let deeper = v.create_hidden(&open, &password(&current), &new_password(DEEPER));
    assert_eq!(deeper.unwrap_err(), VaultError::NoFreeSlot);
}

#[test]
fn erasure_needs_a_closed_profile_and_survives_failures() {
    let [_, host] = both_kinds(47);
    let mut v = vault(&host);
    let open = v
        .create(&new_password(MAIN), params(), 1, true, &mut |_| ())
        .unwrap();
    assert_eq!(v.erase_all().unwrap_err(), VaultError::AlreadyOpen);
    open.lock().unwrap();
    host.world().hardware_fails = true;
    let erased = v.erase_all().unwrap();
    assert_eq!((erased.vault_key, erased.header_wiped), (false, true));
    assert!(!erased.hardware_key);
    assert_eq!(v.exists(), Ok(false));
    // Нема що стирати — не помилка: повтор після збою.
    v.erase_all().unwrap();
}

/// Живлення зникає на кожному кроці примусу. Після перезапуску працює або ще пароль основного
/// (заголовок не встиг), або лише примус, і тоді основного немає.
#[test]
fn power_loss_during_duress_never_opens_both() {
    for host in both_kinds(48) {
        duress_survives_every_crash(&host);
    }
}

fn duress_survives_every_crash(host: &TestHost) {
    let open = with_reserve(host);
    let old = host.world().header.clone();
    let (mk, seed) = (*open.mk.expose(), *open.cont_seed.expose());
    open.lock().unwrap();
    let world = host.world().clone();
    every_crash(
        &world,
        &|host| {
            let _ = enter(&mut vault(host), DURESS);
        },
        &|host, step| {
            let mut v = vault(host);
            if !v.exists().unwrap() {
                // Запис не вдався зовсім — лишалось стерти все.
                return;
            }
            let opened = enter(&mut v, DURESS).unwrap_or_else(|e| panic!("step {step}: {e:?}"));
            let mut open = opened.profile.unwrap();
            assert_eq!(get(&mut open, b"whose").unwrap(), b"reserve", "step {step}");
            open.lock().unwrap();
            assert!(!main_volume_opens(host, &mk, &seed), "step {step}");
            assert_eq!(enter(&mut v, MAIN).unwrap_err(), WRONG, "step {step}");
            if host.world().pepper != PepperKind::None {
                // Копію заголовка, зняту до примусу, чип уже не відкриє (`AUDIT.md` D42).
                host.world().header.clone_from(&old);
                for dead in [MAIN, DURESS] {
                    assert_eq!(enter(&mut v, dead).unwrap_err(), WRONG, "step {step}");
                }
            }
        },
    );
}

#[test]
fn power_loss_while_adding_profiles_keeps_the_main_one() {
    let host = TestHost::new(49);
    let mut open = create(&host);
    put(&mut open, b"whose", b"main");
    open.lock().unwrap();
    let world = host.world().clone();
    every_crash(
        &world,
        &|host| {
            let mut v = vault(host);
            let Ok(mut open) = unlock(&mut v, MAIN) else {
                return;
            };
            let _ = v.create_reserve(&mut open, &password(MAIN));
            let duress = new_password(DURESS);
            let _ = v.add_duress(&mut open, &password(MAIN), &duress, ServerActions::NONE);
            let _ = v.create_hidden(&open, &password(MAIN), &new_password(HIDDEN));
            let _ = open.lock();
        },
        &|host, step| {
            let mut v = vault(host);
            let mut open = unlock(&mut v, MAIN).unwrap_or_else(|e| panic!("step {step}: {e:?}"));
            assert_eq!(get(&mut open, b"whose").unwrap(), b"main");
            assert!(!open.reserve_lost(), "step {step}");
            open.lock().unwrap();
            // Прихований або є, і справний, або його ніби й не було.
            match enter(&mut v, HIDDEN) {
                Ok(opened) => opened.profile.unwrap().lock().unwrap(),
                Err(e) => assert_eq!(e, WRONG, "step {step}"),
            }
        },
    );
}

#[test]
fn power_loss_during_erasure_is_finished_by_a_retry() {
    let host = TestHost::new(50);
    create(&host).lock().unwrap();
    vault(&host).set_lock_look(&[7; 9]).unwrap();
    let world = host.world().clone();
    every_crash(
        &world,
        &|host| {
            let _ = vault(host).erase_all();
        },
        &|host, step| {
            let mut v = vault(host);
            v.erase_all().unwrap();
            let world = host.world().clone();
            let left = world.header.is_some() || world.container.is_some();
            assert!(!left && world.attempts.is_none(), "step {step}");
            assert!(world.lock_look.is_none(), "step {step}");
        },
    );
}

/// Кольори екрана блокування — одні на всі профілі: після примусу вони ті самі, інакше самі сказали б
/// тому, хто примусив, що пароль був не той (інваріант 6).
#[test]
fn lock_colours_say_nothing_about_the_profile() {
    let host = TestHost::new(52);
    let mut v = vault(&host);
    assert!(v.lock_look(9).is_empty());
    with_reserve(&host).lock().unwrap();
    v.set_lock_look(&[7; 9]).unwrap();
    assert_eq!(v.lock_look(9), [7; 9]);
    // Не тієї довжини — стандартні, а не відмова.
    assert!(v.lock_look(8).is_empty());
    let mut v = vault(&host);
    unlock(&mut v, DURESS).unwrap().lock().unwrap();
    assert_eq!(v.lock_look(9), [7; 9]);
    v.set_lock_look(&[]).unwrap();
    assert!(v.lock_look(9).is_empty() && host.world().lock_look.is_none());
}

#[test]
fn lock_settings_belong_to_the_profile() {
    let host = TestHost::new(51);
    let mut open = with_reserve(&host);
    assert_eq!(open.lock_settings(), Ok(crate::LockSettings::default()));
    let strict = crate::LockSettings {
        mode: crate::LockMode::Strict,
        panic_erases: true,
        on_blur: true,
        idle_minutes: 30,
    };
    open.set_lock_settings(strict, &mut Rng(4)).unwrap();
    open.lock().unwrap();
    let mut v = vault(&host);
    let mut open = unlock(&mut v, MAIN).unwrap();
    assert_eq!(open.lock_settings(), Ok(strict));
    open.lock().unwrap();
    assert_eq!(v.check(&password(MAIN)).unwrap().found(), Found::Main);
    let checked = v.check(&password(DURESS)).unwrap();
    assert_eq!(checked.found(), Found::Duress);
    let mut open = v.open(checked).unwrap().profile.unwrap();
    assert_eq!(open.lock_settings(), Ok(crate::LockSettings::default()));
}

/// Після примусу в пам'яті немає ні даних основного, ні його MK.
#[cfg(target_os = "linux")]
#[test]
fn duress_leaves_nothing_of_the_main_profile_in_memory() {
    const MASK: u8 = 0xa5;
    let host = TestHost::new(52);
    let mut v = vault(&host);
    let patterns = {
        let value = ["KGD", "value", "58a1c0"].join("-");
        let mut open = with_reserve(&host);
        put(&mut open, b"secret", value.as_bytes());
        let masked = |bytes: &[u8]| -> Vec<u8> { bytes.iter().map(|b| b ^ MASK).collect() };
        let patterns = [masked(value.as_bytes()), masked(open.mk.expose())];
        open.lock().unwrap();
        patterns
    };
    let open = enter(&mut v, DURESS).unwrap().profile.unwrap();
    for (n, pattern) in patterns.iter().enumerate() {
        let hits = crate::testhost::memory_hits(pattern, MASK);
        assert!(hits.is_empty(), "pattern {n} is still in memory: {hits:#?}");
    }
    open.lock().unwrap();
}

#[test]
fn only_real_damage_counts_as_a_lost_reserve_database() {
    use kg_secmem::SecMemError;
    use kg_store::{ContainerError, DeviceError, DeviceOp, StoreError};
    let gone = [
        VaultError::Damaged,
        VaultError::Store(StoreError::Unauthentic),
        VaultError::Store(StoreError::Corrupt),
    ];
    assert!(gone.iter().all(super::super::reserve_database_gone));
    let passing = [
        VaultError::Store(StoreError::Device(DeviceError {
            op: DeviceOp::Read,
            code: 5,
        })),
        VaultError::Store(StoreError::SecMem(SecMemError::Exhausted)),
        VaultError::Store(StoreError::Container(ContainerError::Poisoned)),
        VaultError::Store(StoreError::NewerSchema),
        VaultError::Newer,
    ];
    assert!(!passing.iter().any(super::super::reserve_database_gone));
}

/// Відповідь перевірки викинули (прийшов тригер) — невдачі не губляться до показу.
#[test]
fn unseen_failures_survive_a_discarded_check() {
    let host = TestHost::new(53);
    let mut v = vault(&host);
    create(&host).lock().unwrap();
    for _ in 0..3 {
        assert_eq!(enter(&mut v, OTHER).unwrap_err(), WRONG);
    }
    let discarded = v.check(&password(MAIN)).unwrap();
    drop(discarded);
    let opened = enter(&mut v, MAIN).unwrap();
    assert_eq!(opened.failed_before, 3);
    v.failures_seen();
    opened.profile.unwrap().lock().unwrap();
    assert_eq!(enter(&mut v, MAIN).unwrap().failed_before, 0);
}

/// Стирання примусу не вдалося — серверні дії однаково віддано.
#[test]
fn server_actions_survive_a_failed_erasure() {
    let host = TestHost::new(54);
    let mut v = vault(&host);
    let mut open = create(&host);
    v.add_duress(
        &mut open,
        &password(MAIN),
        &new_password(DURESS),
        ServerActions::LOG_OUT,
    )
    .unwrap();
    open.lock().unwrap();
    let checked = v.check(&password(DURESS)).unwrap();
    host.world().fail_removal = true;
    let opened = v.open(checked).unwrap();
    assert!(opened.profile.is_none() && opened.erase_failed);
    assert!(opened.server.contains(ServerActions::LOG_OUT));
    host.world().fail_removal = false;
    v.erase_all().unwrap();
    assert_eq!(v.exists(), Ok(false));
}
