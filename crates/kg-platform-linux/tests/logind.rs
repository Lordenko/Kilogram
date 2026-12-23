//! Монітор logind проти приватного `dbus-daemon` і підставного logind на ньому: власник імені
//! `org.freedesktop.login1` — потік тесту, що відповідає на `GetSession` і `Inhibit` і шле
//! сигнали. Системна шина хоста не чіпається.

#![cfg(target_os = "linux")]

#[cfg(test)]
#[path = "support/bus.rs"]
mod bus;
#[cfg(test)]
#[path = "support/fake_logind.rs"]
mod fake_logind;

// У модулі cfg(test): дозволи clippy.toml для тестів (unwrap, panic) діють лише тут.
#[cfg(test)]
mod logind {

    use std::os::fd::AsFd;
    use std::process::Command;
    use std::time::{Duration, Instant};

    use kg_platform::LockTrigger;
    use kg_platform_linux::dbus::conn::Connection;
    use kg_platform_linux::dbus::wire::{Message, Value, field};
    use kg_platform_linux::{LogindError, LogindMonitor};

    use super::fake_logind::{
        Bus, FakeLogind, SESSION, STEP, hint_signal, lock_signal, sleep_signal, wait_readable,
    };

    /// Обробляє, доки умова не виконається чи не мине `STEP`.
    fn poll_until(
        m: &mut LogindMonitor,
        mut done: impl FnMut(&[LockTrigger], &LogindMonitor) -> bool,
    ) {
        let deadline = Instant::now() + STEP;
        let mut seen = Vec::new();
        while Instant::now() < deadline {
            wait_readable(m.as_fd(), Duration::from_millis(20));
            seen.extend(m.poll().unwrap());
            if done(&seen, m) {
                return;
            }
        }
        panic!("condition not reached; triggers seen: {seen:?}");
    }

    #[test]
    fn lock_sleep_and_owner_change() {
        let bus = Bus::start("main");
        let mut logind = FakeLogind::start(&bus.socket);
        let mut m = LogindMonitor::connect_at(&bus.socket).unwrap();

        // Інгібітор сну приходить відповіддю в poll.
        poll_until(&mut m, |_, m| m.has_sleep_delay());
        let first_inhibitor = logind.inhibitors.recv_timeout(STEP).unwrap();

        // Підроблений Lock від іншого з'єднання не проходить: ні розсилкою (її відсікає
        // правило підписки на шині), ні адресно кожному учаснику шини (його відсікає звірка
        // SENDER у моніторі).
        let mut intruder = Connection::connect(&bus.socket, STEP).unwrap();
        intruder.send(lock_signal(), &[]).unwrap();
        let names = intruder
            .call(
                Message::method_call(
                    "org.freedesktop.DBus",
                    "/org/freedesktop/DBus",
                    "org.freedesktop.DBus",
                    "ListNames",
                    vec![],
                ),
                "org.freedesktop.DBus",
                STEP,
            )
            .unwrap();
        let [Value::Array(_, names)] = names.message.body.as_slice() else {
            panic!("ListNames: {:?}", names.message.body);
        };
        let own = intruder.unique_name().to_owned();
        for name in names {
            if let Value::Str(name) = name
                && name.starts_with(':')
                && *name != own
            {
                let mut forged = lock_signal();
                forged
                    .fields
                    .push((field::DESTINATION, Value::Str(name.clone())));
                intruder.send(forged, &[]).unwrap();
            }
        }
        // Чого монітор не розбирає, те він пропускає, а не рветься (AUDIT.md P8): кадр
        // більший за ліміт, багато дескрипторів, потік сміття більший за MAX_PER_POLL.
        let monitor_name = names
            .iter()
            .filter_map(|n| match n {
                Value::Str(n) if n.starts_with(':') && *n != own => Some(n.clone()),
                _ => None,
            })
            .collect::<Vec<_>>();
        for name in &monitor_name {
            let big = format!("string:{}", "A".repeat(100 << 10));
            let status = Command::new("dbus-send")
                .arg(format!("--bus=unix:path={}", bus.socket.display()))
                .args(["--type=signal", &format!("--dest={name}")])
                .args(["/org/example/Big", "org.example.Big.Junk", &big])
                .status()
                .expect("dbus-send is required for these tests");
            assert!(status.success());
            let (a, b) = kg_platform_linux::ipc_pair().unwrap();
            let fds: Vec<_> = (0..12)
                .map(|i| if i % 2 == 0 { a.as_fd() } else { b.as_fd() })
                .collect();
            let mut many = Message::signal(
                "/org/example/Fds",
                "org.example.Fds",
                "Junk",
                (0..12).map(Value::Fd).collect(),
            );
            many.fields
                .push((field::DESTINATION, Value::Str(name.clone())));
            intruder.send(many, &fds).unwrap();
            for _ in 0..200 {
                let mut junk = lock_signal();
                junk.fields
                    .push((field::DESTINATION, Value::Str(name.clone())));
                intruder.send(junk, &[]).unwrap();
            }
        }
        let deadline = Instant::now() + Duration::from_millis(500);
        while Instant::now() < deadline {
            wait_readable(m.as_fd(), Duration::from_millis(20));
            while m.has_buffered() {
                assert_eq!(m.poll().unwrap(), None);
            }
            assert_eq!(m.poll().unwrap(), None);
        }

        logind.emit(lock_signal());
        poll_until(&mut m, |t, _| t.contains(&LockTrigger::SessionLocked));

        // Сон: тригер, потім ядро відпускає інгібітор — logind бачить EOF.
        logind.emit(sleep_signal(true));
        poll_until(&mut m, |t, _| t.contains(&LockTrigger::Sleep));
        assert!(m.has_sleep_delay());
        m.sleep_ready();
        assert!(!m.has_sleep_delay());
        assert!(wait_readable(first_inhibitor.as_fd(), STEP));
        let mut byte = [0u8; 1];
        assert_eq!(rustix::io::read(&first_inhibitor, &mut byte).unwrap(), 0);

        // Після пробудження — новий інгібітор.
        logind.emit(sleep_signal(false));
        poll_until(&mut m, |_, m| m.has_sleep_delay());

        // logind зник — монітор зупиняється, а не мовчить.
        logind.stop();
        let deadline = Instant::now() + STEP;
        loop {
            assert!(Instant::now() < deadline, "owner change not reported");
            wait_readable(m.as_fd(), Duration::from_millis(20));
            match m.poll() {
                Ok(t) => assert_eq!(t, None),
                Err(e) => {
                    assert_eq!(e, LogindError::OwnerChanged);
                    break;
                }
            }
        }
    }

    /// Екран блокування, якого ніхто не просив через logind, видно з `LockedHint`; те, що екран
    /// уже заблоковано, — теж, і рівно раз (`AUDIT.md` D48).
    #[test]
    fn the_locked_hint_is_a_lock() {
        let bus = Bus::start("hint");
        let logind = FakeLogind::start(&bus.socket);
        let mut m = LogindMonitor::connect_at(&bus.socket).unwrap();
        poll_until(&mut m, |_, m| m.has_sleep_delay());
        let mut intruder = Connection::connect(&bus.socket, STEP).unwrap();
        intruder.send(hint_signal(true), &[]).unwrap();
        logind.hint(false);
        let deadline = Instant::now() + Duration::from_millis(300);
        while Instant::now() < deadline {
            wait_readable(m.as_fd(), Duration::from_millis(20));
            assert_eq!(m.poll().unwrap(), None);
        }
        logind.hint(true);
        poll_until(&mut m, |t, _| t == [LockTrigger::SessionLocked]);

        let mut late = LogindMonitor::connect_at(&bus.socket).unwrap();
        assert!(late.has_buffered());
        assert_eq!(late.poll().unwrap(), Some(LockTrigger::SessionLocked));
        poll_until(&mut late, |t, m| {
            assert!(t.is_empty(), "{t:?}");
            m.has_sleep_delay()
        });
    }

    #[test]
    fn session_removed_stops_the_monitor() {
        let bus = Bus::start("removed");
        let logind = FakeLogind::start(&bus.socket);
        let mut m = LogindMonitor::connect_at(&bus.socket).unwrap();
        poll_until(&mut m, |_, m| m.has_sleep_delay());
        let removed = |path: &str| {
            Message::signal(
                "/org/freedesktop/login1",
                "org.freedesktop.login1.Manager",
                "SessionRemoved",
                vec![Value::Str("x".into()), Value::Path(path.into())],
            )
        };
        // Чужа сесія — не наша справа.
        logind.emit(removed("/org/freedesktop/login1/session/_32"));
        logind.emit(removed(SESSION));
        let deadline = Instant::now() + STEP;
        loop {
            assert!(Instant::now() < deadline, "session end not reported");
            wait_readable(m.as_fd(), Duration::from_millis(20));
            match m.poll() {
                Ok(t) => assert_eq!(t, None),
                Err(e) => {
                    assert_eq!(e, LogindError::SessionEnded);
                    break;
                }
            }
        }
    }

    #[test]
    fn no_logind_on_the_bus_is_unavailable() {
        let bus = Bus::start("empty");
        assert_eq!(
            LogindMonitor::connect_at(&bus.socket).unwrap_err(),
            LogindError::Unavailable
        );
        assert_eq!(
            LogindMonitor::connect_at(&bus.socket.with_file_name("missing")).unwrap_err(),
            LogindError::Unavailable
        );
    }

    /// Жива перевірка на справжньому logind (крок 5 пайплайну): `loginctl lock-session` дає
    /// `SessionLocked`, а інгібітор сну видно в `systemd-inhibit --list`. Блокує екран хоста,
    /// тож лише вручну: `cargo test -p kg-platform-linux --test logind -- --ignored`.
    #[test]
    #[ignore = "locks the host session"]
    fn live_lock_session() {
        let mut m = LogindMonitor::connect().unwrap();
        poll_until(&mut m, |_, m| m.has_sleep_delay());
        let list = Command::new("systemd-inhibit")
            .arg("--list")
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&list.stdout).contains("Kilogram"));
        let status = Command::new("loginctl")
            .arg("lock-session")
            .status()
            .unwrap();
        assert!(status.success());
        poll_until(&mut m, |t, _| t.contains(&LockTrigger::SessionLocked));
    }
}
