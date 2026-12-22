//! Діалог вибору файла проти приватного `dbus-daemon` і підставного порталу на ньому. Сесійна
//! шина й портал хоста не чіпаються, діалогів на екрані немає.

#![cfg(target_os = "linux")]

#[cfg(test)]
#[path = "support/bus.rs"]
mod bus;

// У модулі cfg(test): дозволи clippy.toml для тестів (unwrap, panic) діють лише тут.
#[cfg(test)]
mod portal {
    use std::os::fd::AsFd;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    use kg_platform_linux::dbus::conn::Connection;
    use kg_platform_linux::dbus::wire::{Kind, Message, Type, Value, field};
    use kg_platform_linux::{FileChoice, FileDialog, FileRequest, PortalError, SYSTEM_BUS};

    use super::bus::{Bus, STEP, wait_readable};

    const PORTAL: &str = "org.freedesktop.portal.Desktop";
    const REQUEST: &str = "org.freedesktop.portal.Request";
    const OPEN: FileRequest<'_> = FileRequest::Open { title: "Файл" };
    /// Чим шина запускає цей самий тест як портал.
    const ACTIVATED: &str = "KG_TEST_PORTAL_BUS";

    /// Як портал відповідає на `OpenFile` і `SaveFile`.
    #[derive(Clone, Copy)]
    enum Script {
        /// Очікуваний шлях запиту; `Response` шле тест.
        Predicted,
        /// `Response` ще до відповіді на виклик.
        Early,
        /// Свій шлях, як у порталу до 0.9.
        Handle(&'static str),
        Refuse,
    }

    enum Cmd {
        Send(Message),
        Quit,
    }

    /// Підставний портал: потік, що володіє іменем і переказує тесту виклики.
    struct FakePortal {
        cmds: mpsc::Sender<Cmd>,
        calls: mpsc::Receiver<Message>,
        thread: Option<thread::JoinHandle<()>>,
    }

    impl FakePortal {
        fn start(socket: &Path, script: Script) -> Self {
            let (cmds, rx) = mpsc::channel();
            let (calls_tx, calls) = mpsc::channel();
            let (ready_tx, ready) = mpsc::channel();
            let socket = socket.to_path_buf();
            let thread = thread::spawn(move || {
                let mut c = own_portal_name(&socket);
                ready_tx.send(()).unwrap();
                loop {
                    match rx.try_recv() {
                        Ok(Cmd::Send(m)) => {
                            c.send(m, &[]).unwrap();
                        }
                        Ok(Cmd::Quit) | Err(mpsc::TryRecvError::Disconnected) => return,
                        Err(mpsc::TryRecvError::Empty) => {}
                    }
                    wait_readable(c.as_fd(), Duration::from_millis(20));
                    while let Some(r) = c.receive().unwrap() {
                        if r.message.kind == Kind::MethodCall {
                            serve(&mut c, &r.message, script);
                            let _ = calls_tx.send(r.message);
                        }
                    }
                }
            });
            ready.recv_timeout(STEP).unwrap();
            Self {
                cmds,
                calls,
                thread: Some(thread),
            }
        }

        fn emit(&self, m: Message) {
            self.cmds.send(Cmd::Send(m)).unwrap();
        }

        fn call(&self) -> Message {
            self.calls.recv_timeout(STEP).unwrap()
        }

        fn stop(&mut self) {
            let _ = self.cmds.send(Cmd::Quit);
            if let Some(t) = self.thread.take() {
                t.join().unwrap();
            }
        }
    }

    impl Drop for FakePortal {
        fn drop(&mut self) {
            self.stop();
        }
    }

    fn own_portal_name(socket: &Path) -> Connection {
        let mut c = Connection::connect(socket, STEP).unwrap();
        let r = c
            .call(
                Message::method_call(
                    "org.freedesktop.DBus",
                    "/org/freedesktop/DBus",
                    "org.freedesktop.DBus",
                    "RequestName",
                    vec![Value::Str(PORTAL.into()), Value::U32(4)],
                ),
                "org.freedesktop.DBus",
                STEP,
            )
            .unwrap();
        assert_eq!(r.message.body, vec![Value::U32(1)]);
        c
    }

    fn serve(c: &mut Connection, call: &Message, script: Script) {
        if call.member() == Some("Close") {
            return;
        }
        let handle = match script {
            Script::Handle(h) => h.to_owned(),
            _ => handle_of(call),
        };
        if matches!(script, Script::Early) {
            c.send(chosen(&handle, &["file:///early"]), &[]).unwrap();
        }
        let mut reply = Message::method_return(call, vec![Value::Path(handle)]);
        if matches!(script, Script::Refuse) {
            reply = Message::method_return(call, vec![]);
            reply.kind = Kind::Error;
            reply
                .fields
                .push((field::ERROR_NAME, Value::Str("org.example.Refused".into())));
        }
        c.send(reply, &[]).unwrap();
    }

    fn option(call: &Message, key: &str) -> Option<Value> {
        let [Value::Str(_), Value::Str(_), Value::Array(_, options)] = call.body.as_slice() else {
            panic!("unexpected arguments: {:?}", call.body);
        };
        options.iter().find_map(|o| match o {
            Value::DictEntry(k, v) if **k == Value::Str(key.into()) => match &**v {
                Value::Variant(v) => Some((**v).clone()),
                _ => None,
            },
            _ => None,
        })
    }

    /// Шлях запиту за специфікацією порталу.
    fn handle_of(call: &Message) -> String {
        let Some(Value::Str(token)) = option(call, "handle_token") else {
            panic!("no handle_token");
        };
        let sender = call.sender().unwrap()[1..].replace('.', "_");
        format!("/org/freedesktop/portal/desktop/request/{sender}/{token}")
    }

    fn response(handle: &str, code: u32, uris: &[&str]) -> Message {
        let uris = uris.iter().map(|u| Value::Str((*u).into())).collect();
        let uris = Value::Array(Type::Basic(b's'), uris);
        let results = Value::Array(
            Type::DictEntry(Box::new(Type::Basic(b's')), Box::new(Type::Variant)),
            vec![Value::DictEntry(
                Box::new(Value::Str("uris".into())),
                Box::new(Value::Variant(Box::new(uris))),
            )],
        );
        Message::signal(handle, REQUEST, "Response", vec![Value::U32(code), results])
    }

    fn chosen(handle: &str, uris: &[&str]) -> Message {
        response(handle, 0, uris)
    }

    /// Чекає на кінець діалогу.
    fn finish(d: &mut FileDialog) -> Result<FileChoice, PortalError> {
        let deadline = Instant::now() + STEP;
        while Instant::now() < deadline {
            if let Some(choice) = d.poll()? {
                return Ok(choice);
            }
            if !d.has_buffered() {
                wait_readable(d.as_fd(), Duration::from_millis(20));
            }
        }
        panic!("no answer from the dialog");
    }

    #[test]
    fn open_returns_the_chosen_file() {
        let bus = Bus::start("portal-open");
        let portal = FakePortal::start(&bus.socket, Script::Predicted);
        let mut d = FileDialog::open_at(&bus.socket, &OPEN).unwrap();
        let call = portal.call();
        assert_eq!(call.member(), Some("OpenFile"));
        assert_eq!(call.path(), Some("/org/freedesktop/portal/desktop"));
        assert_eq!(call.interface(), Some("org.freedesktop.portal.FileChooser"));
        assert_eq!(
            call.body[..2],
            [Value::Str(String::new()), Value::Str("Файл".into())]
        );
        assert_eq!(option(&call, "multiple"), Some(Value::Bool(false)));
        assert_eq!(option(&call, "modal"), Some(Value::Bool(true)));
        assert_eq!(d.poll().unwrap(), None);

        portal.emit(chosen(&handle_of(&call), &["file:///tmp/a%20b"]));
        assert_eq!(
            finish(&mut d).unwrap(),
            FileChoice::Chosen(PathBuf::from("/tmp/a b"))
        );
        // Діалогу вже немає — і закривати нічого.
        drop(d);
        assert!(
            portal
                .calls
                .recv_timeout(Duration::from_millis(200))
                .is_err()
        );
    }

    #[test]
    fn save_suggests_a_safe_name_and_can_be_cancelled() {
        let bus = Bus::start("portal-save");
        let portal = FakePortal::start(&bus.socket, Script::Predicted);
        for code in [1, 2] {
            let request = FileRequest::Save {
                title: "Зберегти",
                name: "../\u{202E}звіт.pdf",
            };
            let mut d = FileDialog::open_at(&bus.socket, &request).unwrap();
            let call = portal.call();
            assert_eq!(call.member(), Some("SaveFile"));
            assert_eq!(
                option(&call, "current_name"),
                Some(Value::Str("звіт.pdf".into()))
            );
            portal.emit(response(&handle_of(&call), code, &[]));
            assert_eq!(finish(&mut d).unwrap(), FileChoice::Cancelled);
        }
    }

    #[test]
    fn answer_before_the_reply_is_not_lost() {
        let bus = Bus::start("portal-early");
        let _portal = FakePortal::start(&bus.socket, Script::Early);
        let mut d = FileDialog::open_at(&bus.socket, &OPEN).unwrap();
        assert!(d.has_buffered());
        assert_eq!(
            d.poll().unwrap(),
            Some(FileChoice::Chosen(PathBuf::from("/early")))
        );
    }

    #[test]
    fn another_handle_is_followed() {
        const OTHER: &str = "/org/freedesktop/portal/desktop/request/old/77";
        let bus = Bus::start("portal-handle");
        let portal = FakePortal::start(&bus.socket, Script::Handle(OTHER));
        let mut d = FileDialog::open_at(&bus.socket, &OPEN).unwrap();
        portal.emit(chosen(OTHER, &["file:///old"]));
        assert_eq!(
            finish(&mut d).unwrap(),
            FileChoice::Chosen(PathBuf::from("/old"))
        );
    }

    #[test]
    fn strangers_do_not_answer() {
        let bus = Bus::start("portal-forged");
        let portal = FakePortal::start(&bus.socket, Script::Predicted);
        let mut d = FileDialog::open_at(&bus.socket, &OPEN).unwrap();
        let call = portal.call();
        let handle = handle_of(&call);
        // Адресно, повз підписку, і більше за один прохід `poll`.
        let mut intruder = Connection::connect(&bus.socket, STEP).unwrap();
        for _ in 0..200 {
            let mut forged = chosen(&handle, &["file:///etc/passwd"]);
            forged.fields.push((
                field::DESTINATION,
                Value::Str(call.sender().unwrap().into()),
            ));
            intruder.send(forged, &[]).unwrap();
        }
        let deadline = Instant::now() + Duration::from_millis(300);
        while Instant::now() < deadline {
            assert_eq!(d.poll().unwrap(), None);
            wait_readable(d.as_fd(), Duration::from_millis(20));
        }
        // Портал, але про інший запит.
        portal.emit(chosen(&format!("{handle}x"), &["file:///other"]));
        portal.emit(chosen(&handle, &["file:///real"]));
        assert_eq!(
            finish(&mut d).unwrap(),
            FileChoice::Chosen(PathBuf::from("/real"))
        );
    }

    #[test]
    fn broken_answers_are_errors() {
        let bus = Bus::start("portal-bad");
        let portal = FakePortal::start(&bus.socket, Script::Predicted);
        for uris in [
            &[][..],
            &["file:///a", "file:///b"],
            &["file://host/a"],
            &["file:///a%0"],
            &["file:///a%00"],
            &["a"],
        ] {
            let mut d = FileDialog::open_at(&bus.socket, &OPEN).unwrap();
            portal.emit(chosen(&handle_of(&portal.call()), uris));
            assert_eq!(finish(&mut d), Err(PortalError::BadAnswer), "{uris:?}");
        }
    }

    #[test]
    fn dropping_the_dialog_closes_it() {
        let bus = Bus::start("portal-drop");
        let portal = FakePortal::start(&bus.socket, Script::Predicted);
        let d = FileDialog::open_at(&bus.socket, &OPEN).unwrap();
        let handle = handle_of(&portal.call());
        drop(d);
        let close = portal.call();
        assert_eq!(close.member(), Some("Close"));
        assert_eq!(close.interface(), Some(REQUEST));
        assert_eq!(close.path(), Some(handle.as_str()));
    }

    #[test]
    fn portal_that_vanishes_ends_the_dialog() {
        let bus = Bus::start("portal-gone");
        let mut portal = FakePortal::start(&bus.socket, Script::Predicted);
        let mut d = FileDialog::open_at(&bus.socket, &OPEN).unwrap();
        portal.stop();
        assert_eq!(finish(&mut d), Err(PortalError::OwnerChanged));
    }

    #[test]
    fn refusal_and_absence_are_told_apart() {
        let bus = Bus::start("portal-none");
        for socket in [bus.socket.clone(), bus.socket.with_file_name("missing")] {
            assert_eq!(
                FileDialog::open_at(&socket, &OPEN).unwrap_err(),
                PortalError::Unavailable
            );
        }
        let _portal = FakePortal::start(&bus.socket, Script::Refuse);
        assert_eq!(
            FileDialog::open_at(&bus.socket, &OPEN).unwrap_err(),
            PortalError::Bus(kg_platform_linux::dbus::conn::BusError::Call)
        );
    }

    #[test]
    fn bus_starts_the_portal_when_it_is_needed() {
        let bus = Bus::start("portal-start");
        let exe = std::env::current_exe().unwrap();
        std::fs::write(
            bus.socket.with_file_name("services").join("portal.service"),
            format!(
                "[D-BUS Service]\nName={PORTAL}\nExec=/usr/bin/env {ACTIVATED}='{}' '{}' --exact portal::activated_portal\n",
                bus.socket.display(),
                exe.display()
            ),
        )
        .unwrap();
        let mut d = FileDialog::open_at(&bus.socket, &OPEN).unwrap();
        assert_eq!(
            finish(&mut d).unwrap(),
            FileChoice::Chosen(PathBuf::from("/early"))
        );
    }

    /// Не тест, а портал, який запускає шина з `bus_starts_the_portal_when_it_is_needed`.
    #[test]
    fn activated_portal() {
        let Some(socket) = std::env::var_os(ACTIVATED) else {
            return;
        };
        let mut c = own_portal_name(Path::new(&socket));
        // До кінця шини: тоді `receive` поверне помилку.
        loop {
            wait_readable(c.as_fd(), STEP);
            match c.receive() {
                Ok(Some(r)) if r.message.kind == Kind::MethodCall => {
                    serve(&mut c, &r.message, Script::Early);
                }
                Ok(_) => {}
                Err(_) => return,
            }
        }
    }

    /// Шину, яку слухає інший користувач, відхиляємо. Іншого користувача в тестах немає, тож —
    /// системна шина хоста (лише `Hello`): `cargo test --test portal -- --ignored`.
    #[test]
    #[ignore = "connects to the host system bus"]
    fn bus_of_another_user_is_refused() {
        assert_eq!(
            FileDialog::open_at(Path::new(SYSTEM_BUS), &OPEN).unwrap_err(),
            PortalError::NotOurs
        );
    }
}
