//! Монітор logind проти приватного `dbus-daemon` і підставного logind на ньому: власник імені
//! `org.freedesktop.login1` — потік тесту, що відповідає на `GetSession` і `Inhibit` і шле
//! сигнали. Системна шина хоста не чіпається.

#![cfg(target_os = "linux")]

// У модулі cfg(test): дозволи clippy.toml для тестів (unwrap, panic) діють лише тут.
#[cfg(test)]
mod logind {

    use std::io::{BufRead, BufReader};
    use std::os::fd::{AsFd, OwnedFd};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    use kg_platform::LockTrigger;
    use kg_platform_linux::dbus::conn::Connection;
    use kg_platform_linux::dbus::wire::{Kind, Message, Value, field};
    use kg_platform_linux::{LogindError, LogindMonitor};
    use rustix::event::{PollFd, PollFlags, Timespec, poll};

    const SESSION: &str = "/org/freedesktop/login1/session/_31";
    const LOGIND: &str = "org.freedesktop.login1";
    const STEP: Duration = Duration::from_secs(5);

    /// Приватна шина в тимчасовому каталозі; гине разом зі значенням.
    struct Bus {
        daemon: Child,
        dir: PathBuf,
        socket: PathBuf,
    }

    impl Bus {
        fn start(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("kg-dbus-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir(&dir).unwrap();
            let socket = dir.join("bus");
            let mut daemon = Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--nopidfile", "--print-address=1"])
                .arg(format!("--address=unix:path={}", socket.display()))
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .expect("dbus-daemon is required for these tests");
            // Адреса в stdout — знак, що сокет уже слухає.
            let mut line = String::new();
            BufReader::new(daemon.stdout.take().unwrap())
                .read_line(&mut line)
                .unwrap();
            assert!(line.starts_with("unix:path="), "{line}");
            Self {
                daemon,
                dir,
                socket,
            }
        }
    }

    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    enum Cmd {
        Signal(Message),
        Quit,
    }

    /// Підставний logind: володіє іменем і відповідає на виклики монітора.
    struct FakeLogind {
        cmds: mpsc::Sender<Cmd>,
        /// Наші кінці інгібіторів: EOF на них — монітор відпустив сон.
        inhibitors: mpsc::Receiver<OwnedFd>,
        thread: Option<thread::JoinHandle<()>>,
    }

    impl FakeLogind {
        fn start(socket: &Path) -> Self {
            let (cmds, rx) = mpsc::channel();
            let (inh_tx, inhibitors) = mpsc::channel();
            let (ready_tx, ready) = mpsc::channel();
            let socket = socket.to_path_buf();
            let thread = thread::spawn(move || {
                let mut c = Connection::connect(&socket, STEP).unwrap();
                let r = c
                    .call(
                        Message::method_call(
                            "org.freedesktop.DBus",
                            "/org/freedesktop/DBus",
                            "org.freedesktop.DBus",
                            "RequestName",
                            vec![Value::Str(LOGIND.into()), Value::U32(4)],
                        ),
                        "org.freedesktop.DBus",
                        STEP,
                    )
                    .unwrap();
                assert_eq!(r.message.body, vec![Value::U32(1)]);
                ready_tx.send(()).unwrap();
                loop {
                    match rx.try_recv() {
                        Ok(Cmd::Signal(m)) => {
                            c.send(m, &[]).unwrap();
                        }
                        Ok(Cmd::Quit) | Err(mpsc::TryRecvError::Disconnected) => return,
                        Err(mpsc::TryRecvError::Empty) => {}
                    }
                    wait_readable(c.as_fd(), Duration::from_millis(20));
                    while let Some(r) = c.receive().unwrap() {
                        let m = r.message;
                        if m.kind != Kind::MethodCall {
                            continue;
                        }
                        match m.member() {
                            Some("GetSession") => {
                                c.send(
                                    Message::method_return(&m, vec![Value::Path(SESSION.into())]),
                                    &[],
                                )
                                .unwrap();
                            }
                            Some("Inhibit") => {
                                let (ours, theirs) = kg_platform_linux::ipc_pair().unwrap();
                                c.send(
                                    Message::method_return(&m, vec![Value::Fd(0)]),
                                    &[theirs.as_fd()],
                                )
                                .unwrap();
                                inh_tx.send(ours).unwrap();
                            }
                            _ => {}
                        }
                    }
                }
            });
            ready.recv_timeout(STEP).unwrap();
            Self {
                cmds,
                inhibitors,
                thread: Some(thread),
            }
        }

        fn emit(&self, m: Message) {
            self.cmds.send(Cmd::Signal(m)).unwrap();
        }

        fn stop(&mut self) {
            let _ = self.cmds.send(Cmd::Quit);
            if let Some(t) = self.thread.take() {
                t.join().unwrap();
            }
        }
    }

    impl Drop for FakeLogind {
        fn drop(&mut self) {
            self.stop();
        }
    }

    fn wait_readable(fd: std::os::fd::BorrowedFd<'_>, d: Duration) -> bool {
        let ts = Timespec::try_from(d).unwrap();
        let mut pfd = [PollFd::new(&fd, PollFlags::IN)];
        poll(&mut pfd, Some(&ts)).unwrap() > 0
    }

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

    fn lock_signal() -> Message {
        Message::signal(SESSION, "org.freedesktop.login1.Session", "Lock", vec![])
    }

    fn sleep_signal(start: bool) -> Message {
        Message::signal(
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
            "PrepareForSleep",
            vec![Value::Bool(start)],
        )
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
            LogindMonitor::connect_at(&bus.dir.join("missing")).unwrap_err(),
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
