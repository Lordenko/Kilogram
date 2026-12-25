//! Діалог вибору файла наживо: справжній процес діалогу в пісочниці проти підставного порталу на
//! приватній шині. Портал хоста не чіпається.
//!
//! Без libtest: процес діалогу запускає лише головний потік. Роль ядра грає цей самий бінарник із
//! `--core`, тож його можна вбити; він же, запущений із `--file-dialog`, — процес діалогу.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)]

#[cfg(target_os = "linux")]
#[path = "../../kg-platform-linux/tests/support/bus.rs"]
mod bus;
#[cfg(target_os = "linux")]
#[path = "../../kg-platform-linux/tests/support/fake_portal.rs"]
mod fake_portal;

#[cfg(target_os = "linux")]
mod linux {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::fd::AsFd;
    use std::os::unix::net::UnixStream;
    use std::process::{Child, ChildStdout, Command, ExitCode, Stdio};
    use std::time::{Duration, Instant};

    use kg_platform_linux::dbus::wire::{Message, Value};
    use kg_platform_linux::{ChildCommand, ipc_pair};
    use rustix::process::{Pid, Signal, kill_process};

    use super::fake_portal::{
        Bus, FakePortal, REQUEST, STEP, Script, addressed, chosen, handle_of, motion_changed,
        option, response, scheme_changed, wait_readable,
    };

    const KILOGRAM: &str = env!("CARGO_BIN_EXE_kilogram");
    const SESSION_BUS: &str = "KG_DEV_SESSION_BUS";
    /// Замість імені для збереження: вибрати кілька файлів.
    const MANY: &str = "--many";

    /// Роль ядра: просить діалог і розповідає рядками, чим скінчилось.
    fn core(save: Option<&str>) -> ExitCode {
        let many = save == Some(MANY);
        let Some(dialog) = kg_core::Trial::open(save.filter(|_| !many), many) else {
            println!("no dialog");
            return ExitCode::FAILURE;
        };
        println!("{}", dialog.pid());
        match dialog.finish() {
            Ok(paths) => {
                let paths: Vec<_> = paths.iter().map(|path| path.to_str().unwrap()).collect();
                println!("chosen {}", paths.join(" | "));
            }
            Err(false) => println!("cancelled"),
            Err(true) => println!("failed"),
        }
        ExitCode::SUCCESS
    }

    struct Core {
        process: Child,
        says: BufReader<ChildStdout>,
        dialog: u32,
    }

    impl Core {
        fn start(bus: &Bus, save: Option<&str>) -> Self {
            let mut process = Command::new(std::env::current_exe().unwrap())
                .arg("--core")
                .args(save)
                .env(SESSION_BUS, &bus.socket)
                .env("LC_ALL", "uk_UA.UTF-8")
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let says = BufReader::new(process.stdout.take().unwrap());
            let mut core = Self {
                process,
                says,
                dialog: 0,
            };
            core.dialog = core.line().parse().unwrap();
            core
        }

        fn line(&mut self) -> String {
            assert!(wait_readable(self.says.get_ref().as_fd(), STEP), "silence");
            let mut line = String::new();
            self.says.read_line(&mut line).unwrap();
            line.trim_end().to_owned()
        }

        fn ends(mut self, how: &str) {
            assert_eq!(self.line(), how);
            assert!(self.process.wait().unwrap().success());
            assert!(!alive(self.dialog));
        }
    }

    fn alive(pid: u32) -> bool {
        std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
            let state = stat.rsplit_once(')').map(|(_, rest)| rest.trim_start());
            state.is_some_and(|s| !s.starts_with('Z'))
        })
    }

    fn assert_dies(pid: u32) {
        let begin = Instant::now();
        while alive(pid) {
            assert!(begin.elapsed() < STEP, "the dialog process outlived");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn the_choice_reaches_the_core() {
        const OTHER: &str = "/org/freedesktop/portal/desktop/request/old/77";
        let bus = Bus::start("dialog-open");
        let portal = FakePortal::start(&bus.socket, Script::Predicted);
        let core = Core::start(&bus, None);
        let call = portal.call();
        assert_eq!(call.member(), Some("OpenFile"));
        assert_eq!(call.body.get(1), Some(&Value::Str("Виберіть файл".into())));
        // Чого вимагає справжній портал: підставний цього не перевіряє.
        std::fs::File::open(format!("/proc/{}/root", core.dialog)).unwrap();
        let read = |what| std::fs::read(format!("/proc/{}/{what}", core.dialog)).unwrap();
        assert_eq!(read("comm"), b"kilogram-dialog\n");
        let cmdline = read("cmdline");
        assert!(cmdline.ends_with(b"\0--file-dialog\0"));
        let environment = String::from_utf8(read("environ")).unwrap();
        let mut names = environment.split_terminator('\0').map(|variable| {
            let (name, _) = variable.split_once('=').unwrap();
            name
        });
        assert!(names.all(|name| [SESSION_BUS, "KG_IPC_FD"].contains(&name)));
        portal.emit(chosen(&handle_of(&call), &["file:///tmp/a%20b"]));
        core.ends("chosen /tmp/a b");
        drop(portal);

        for (script, path) in [
            (Script::Early, "chosen /early"),
            (Script::Handle(OTHER), "chosen /old"),
        ] {
            let portal = FakePortal::start(&bus.socket, script);
            let core = Core::start(&bus, None);
            let call = portal.call();
            portal.emit(addressed(&call, chosen(OTHER, &["file:///old"])));
            core.ends(path);
        }
    }

    fn several_files_can_be_chosen() {
        let bus = Bus::start("dialog-many");
        let portal = FakePortal::start(&bus.socket, Script::Predicted);
        let ask = |uris: &[&str], how: &str| {
            let core = Core::start(&bus, Some(MANY));
            let call = portal.call();
            assert_eq!(call.member(), Some("OpenFile"));
            assert_eq!(call.body.get(1), Some(&Value::Str("Виберіть файли".into())));
            assert_eq!(option(&call, "multiple"), Some(Value::Bool(true)));
            portal.emit(chosen(&handle_of(&call), uris));
            core.ends(how);
        };
        ask(&["file:///b", "file:///a%20b"], "chosen /b | /a b");
        ask(&["file:///b"; 11], "failed");
        ask(&["file:///b", "https://example.org/a"], "failed");
        // Один просили — один і мусить бути.
        let core = Core::start(&bus, None);
        let call = portal.call();
        assert_eq!(option(&call, "multiple"), Some(Value::Bool(false)));
        portal.emit(chosen(&handle_of(&call), &["file:///a", "file:///b"]));
        core.ends("failed");
    }

    fn saving_can_be_cancelled() {
        let bus = Bus::start("dialog-save");
        let portal = FakePortal::start(&bus.socket, Script::Predicted);
        let core = Core::start(&bus, Some("../звіт.pdf"));
        let call = portal.call();
        assert_eq!(call.member(), Some("SaveFile"));
        let name = Value::Str("звіт.pdf".into());
        assert_eq!(option(&call, "current_name"), Some(name));
        portal.emit(response(&handle_of(&call), 1, &[]));
        core.ends("cancelled");
    }

    fn no_portal_is_a_failure() {
        let bus = Bus::start("dialog-none");
        Core::start(&bus, None).ends("failed");
        let refuses = FakePortal::start(&bus.socket, Script::Refuse);
        Core::start(&bus, None).ends("failed");
        drop(refuses);
        let mut portal = FakePortal::start(&bus.socket, Script::Predicted);
        let core = Core::start(&bus, None);
        portal.call();
        portal.stop();
        core.ends("failed");
    }

    fn a_killed_dialog_is_a_failure() {
        let bus = Bus::start("dialog-kill");
        let portal = FakePortal::start(&bus.socket, Script::Predicted);
        let core = Core::start(&bus, None);
        portal.call();
        let pid = Pid::from_raw(core.dialog.try_into().unwrap()).unwrap();
        kill_process(pid, Signal::KILL).unwrap();
        core.ends("failed");
    }

    fn the_dialog_dies_with_the_core() {
        let bus = Bus::start("dialog-orphan");
        let portal = FakePortal::start(&bus.socket, Script::Predicted);
        let mut core = Core::start(&bus, None);
        portal.call();
        core.process.kill().unwrap();
        core.process.wait().unwrap();
        assert_dies(core.dialog);
    }

    /// Ядро живе, але закрило канал: процес закриває діалог і виходить сам.
    fn a_closed_channel_closes_the_dialog() {
        let bus = Bus::start("dialog-close");
        let portal = FakePortal::start(&bus.socket, Script::Predicted);
        let (ours, theirs) = ipc_pair().unwrap();
        let mut ours = UnixStream::from(ours);
        ours.write_all(b"\x01\x01\0t").unwrap();
        let environment = vec![(SESSION_BUS.into(), bus.socket.clone().into())];
        let command = ChildCommand::new(KILOGRAM).arg("--file-dialog");
        let mut child = command.env(environment).spawn(theirs).unwrap();
        let handle = handle_of(&portal.call());
        drop(ours);
        let close: Message = portal.call();
        assert_eq!(close.member(), Some("Close"));
        assert_eq!(close.interface(), Some(REQUEST));
        assert_eq!(close.path(), Some(handle.as_str()));
        assert_eq!(child.wait().unwrap().code(), Some(1));
    }

    /// Прохання не за форматом: до порталу не доходить.
    fn broken_requests_are_refused() {
        let bus = Bus::start("dialog-broken");
        let portal = FakePortal::start(&bus.socket, Script::Early);
        // На байт довше за найдовшу адресу.
        let long = [&b"\x01\x01\x08"[..], &[b'a'; 0x801]].concat();
        let file = b"\x04\x0c\0file:///etc/";
        for request in [b"\x05\x01\0t", &file[..], b"\x01\x01\0\xff", &long] {
            let (ours, theirs) = ipc_pair().unwrap();
            let mut ours = UnixStream::from(ours);
            ours.write_all(request).unwrap();
            let environment = vec![(SESSION_BUS.into(), bus.socket.clone().into())];
            let command = ChildCommand::new(KILOGRAM).arg("--file-dialog");
            let mut child = command.env(environment).spawn(theirs).unwrap();
            assert_eq!(child.wait().unwrap().code(), Some(1));
            let mut said = Vec::new();
            // Непрочитане прохання робить з кінця потоку `ECONNRESET`.
            let _ = ours.read_to_end(&mut said);
            assert!(said.is_empty());
        }
        assert!(portal.calls.try_recv().is_err());
    }

    /// Процес теми: каже одразу й на кожну зміну, а портал, що перезапустився, питає знову.
    fn the_theme_follows_the_system() {
        let bus = Bus::start("theme");
        let mut portal = FakePortal::start(&bus.socket, Script::Scheme(1, 0));
        let (ours, theirs) = ipc_pair().unwrap();
        let mut ours = UnixStream::from(ours);
        let environment = vec![(SESSION_BUS.into(), bus.socket.clone().into())];
        let command = ChildCommand::new(KILOGRAM).arg("--system-theme");
        let mut child = command.env(environment).spawn(theirs).unwrap();
        let mut heard = || {
            assert!(wait_readable(ours.as_fd(), STEP), "silence");
            let mut byte = [0];
            ours.read_exact(&mut byte).unwrap();
            byte[0]
        };
        assert_eq!(heard(), 1);
        let ask = portal.call();
        assert_eq!(ask.member(), Some("ReadOne"));
        // Чого вимагає справжній портал: підставний цього не перевіряє.
        std::fs::File::open(format!("/proc/{}/root", child.id())).unwrap();
        // Те саме вдруге — не новина.
        for number in [1, 2, 1] {
            portal.emit(scheme_changed(number));
        }
        assert_eq!([heard(), heard()], [0, 1]);
        for number in [0, 1, 0] {
            portal.emit(motion_changed(number));
        }
        assert_eq!([heard(), heard()], [3, 1]);
        portal.stop();
        let _portal = FakePortal::start(&bus.socket, Script::Scheme(0, 1));
        assert_eq!(heard(), 2);
        drop(ours);
        assert_eq!(child.wait().unwrap().code(), Some(0));
    }

    fn without_a_portal_there_is_no_theme() {
        let bus = Bus::start("theme-none");
        let (ours, theirs) = ipc_pair().unwrap();
        let environment = vec![(SESSION_BUS.into(), bus.socket.clone().into())];
        let command = ChildCommand::new(KILOGRAM).arg("--system-theme");
        let mut child = command.env(environment).spawn(theirs).unwrap();
        assert_eq!(child.wait().unwrap().code(), Some(0));
        let mut said = Vec::new();
        UnixStream::from(ours).read_to_end(&mut said).unwrap();
        assert!(said.is_empty());
    }

    fn started_by_hand_it_says_nothing() {
        let command = |arguments: &[&str]| {
            let mut command = Command::new(KILOGRAM);
            command.args(arguments).env_remove("KG_IPC_FD").output()
        };
        for argument in ["--file-dialog", "--system-theme"] {
            let output = command(&[argument]).unwrap();
            assert_eq!(output.status.code(), Some(2));
            assert!(output.stdout.is_empty() && output.stderr.is_empty());
        }
        let output = command(&["--file-dialog", "more"]).unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stderr.starts_with(b"usage"));
    }

    pub fn main() -> ExitCode {
        let mut arguments = std::env::args().skip(1);
        match arguments.next().as_deref() {
            Some("--file-dialog") => return kg_core::run(),
            Some("--core") => return core(arguments.next().as_deref()),
            _ => {}
        }
        the_choice_reaches_the_core();
        several_files_can_be_chosen();
        saving_can_be_cancelled();
        no_portal_is_a_failure();
        a_killed_dialog_is_a_failure();
        the_dialog_dies_with_the_core();
        a_closed_channel_closes_the_dialog();
        broken_requests_are_refused();
        the_theme_follows_the_system();
        without_a_portal_there_is_no_theme();
        started_by_hand_it_says_nothing();
        println!("dialog: ok");
        ExitCode::SUCCESS
    }
}

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    linux::main()
}

#[cfg(not(target_os = "linux"))]
fn main() {}
