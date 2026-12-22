//! Запуск дочірнього процесу — без libtest: `ChildCommand::spawn` працює лише з головного
//! потоку, а libtest ганяє тести в інших. Кожна перевірка повертає `Err` з описом замість
//! паніки; `main` збирає всі.
//!
//! Дочірній — `/bin/bash`, а не `/bin/sh`: dash (sh в образі CI) не вміє перенаправлення на
//! дескриптор із двозначним номером.

#[cfg(target_os = "linux")]
mod linux {
    use std::ffi::OsString;
    use std::io::{BufRead, BufReader, Read};
    use std::os::fd::{AsRawFd, OwnedFd};
    use std::os::unix::net::UnixStream;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use kg_platform_linux::{
        ChildCommand, IPC_FD_ENV, Notice, Sandbox, Signals, enter_child, ipc_pair, landlock_abi,
    };
    use rustix::fs::{Mode, OFlags, open};

    type Check = Result<(), String>;

    fn ensure(cond: bool, what: impl FnOnce() -> String) -> Check {
        if cond { Ok(()) } else { Err(what()) }
    }

    fn os<T, E: std::fmt::Debug>(r: Result<T, E>, what: &str) -> Result<T, String> {
        r.map_err(|e| format!("{what}: {e:?}"))
    }

    const BASH: &str = "/bin/bash";

    /// Дочірній бачить лише задане середовище, `KG_IPC_FD` і жодного дескриптора ядра, крім
    /// свого кінця IPC — навіть відкритого без `CLOEXEC`.
    fn child_gets_only_its_fd_and_env() -> Check {
        // Без CLOEXEC навмисно: такий дескриптор лишила б бібліотека, що не знає про exec.
        let leak: OwnedFd = os(
            open("/dev/null", OFlags::RDONLY, Mode::empty()),
            "open /dev/null",
        )?;
        let (core, ui) = os(ipc_pair(), "ipc_pair")?;
        let script = r#"
            if [ -e "/proc/self/fd/$1" ]; then leak=yes; else leak=no; fi
            printf '%s|%s|%s|%s' "$KG_IPC_FD" "$leak" "${CARGO_MANIFEST_DIR-unset}" "$GIVEN" >&"$KG_IPC_FD"
        "#;
        let ui_fd = ui.as_raw_fd();
        let mut child = os(
            ChildCommand::new(BASH)
                .arg("-c")
                .arg(script)
                .arg("kg-test")
                .arg(leak.as_raw_fd().to_string())
                .env(vec![(OsString::from("GIVEN"), OsString::from("yes"))])
                .spawn(ui),
            "spawn",
        )?;
        let mut out = String::new();
        os(
            UnixStream::from(core).read_to_string(&mut out),
            "read from child",
        )?;
        let status = os(child.wait(), "wait")?;
        ensure(status.success(), || format!("child status {status:?}"))?;
        // Дочірній закрив свій кінець, а копія ядра закрита в spawn: read_to_string дочекався EOF.
        let expected = format!("{ui_fd}|no|unset|yes");
        ensure(out == expected, || {
            format!("child saw {out:?}, want {expected:?}")
        })
    }

    fn kill_stops_a_blocked_child() -> Check {
        let (_core, ui) = os(ipc_pair(), "ipc_pair")?;
        let mut child = os(
            ChildCommand::new(BASH)
                .arg("-c")
                .arg(r#"read -r -u "$KG_IPC_FD" line"#)
                .spawn(ui),
            "spawn",
        )?;
        ensure(matches!(child.try_wait(), Ok(None)), || {
            "child exited before kill".into()
        })?;
        let status = os(child.kill(), "kill")?;
        ensure(status.signal() == Some(libc::SIGKILL), || {
            format!("status {status:?}")
        })?;
        // Повторне вбивство вже зібраного — не помилка.
        os(child.kill(), "second kill").map(|_| ())
    }

    /// Ядро чекає на сигнали через `signalfd`, тож тримає їх заблокованими, а дочірній — ні.
    fn child_has_no_blocked_signals() -> Check {
        let signals = os(Signals::watch(), "watch signals")?;
        let (core, ui) = os(ipc_pair(), "ipc_pair")?;
        let script = r#"
            while read -r name value; do
                [ "$name" = SigBlk: ] && printf '%s' "$value" >&"$KG_IPC_FD"
            done < /proc/self/status
        "#;
        let command = ChildCommand::new(BASH).arg("-c").arg(script);
        let mut child = os(command.spawn(ui), "spawn")?;
        let mut blocked = String::new();
        let read = UnixStream::from(core).read_to_string(&mut blocked);
        os(read, "read from child")?;
        os(child.wait(), "wait")?;
        ensure(blocked == "0000000000000000", || {
            format!("the child blocks {blocked}")
        })?;
        // А сам сигнал приходить дескриптором і процесу не вбиває.
        ensure(matches!(signals.read(), Ok(None)), || "stray signal".into())?;
        let me = rustix::process::getpid();
        os(
            rustix::process::kill_process(me, rustix::process::Signal::TERM),
            "kill",
        )?;
        ensure(matches!(signals.read(), Ok(Some(Notice::Exit))), || {
            "SIGTERM did not arrive".into()
        })
    }

    /// Що може дочірній у пісочниці: `write` — файл у тимчасовому каталозі, `dev` — `/dev/null`,
    /// `tcp` — з'єднання, `signal` — сигнал батькові (нульовий, лише перевірка права).
    fn attempts(sandbox: Sandbox) -> Result<String, String> {
        let dir = std::path::Path::new("/tmp").join(format!("kg-sandbox-{}", std::process::id()));
        os(std::fs::create_dir_all(&dir), "temp dir")?;
        let port = os(std::net::TcpListener::bind("127.0.0.1:0"), "listen")?;
        let number = os(port.local_addr(), "port")?.port();
        let (core, ui) = os(ipc_pair(), "ipc_pair")?;
        let script = r#"
            try() { if ("$@") 2>/dev/null; then echo -n yes; else echo -n no; fi; }
            write() { echo text > "$DIR/file"; }
            dev() { echo text > /dev/null; }
            tcp() { exec 9<>"/dev/tcp/127.0.0.1/$PORT"; }
            signal() { kill -0 "$PPID"; }
            {
                echo -n "write=";  try write
                echo -n " dev=";    try dev
                echo -n " tcp=";    try tcp
                echo -n " signal="; try signal
            } >&"$KG_IPC_FD"
        "#;
        let command = ChildCommand::new(BASH).arg("-c").arg(script).env(vec![
            ("DIR".into(), dir.clone().into_os_string()),
            ("PORT".into(), number.to_string().into()),
        ]);
        let mut child = os(command.sandbox(sandbox).spawn(ui), "spawn")?;
        let mut said = String::new();
        os(UnixStream::from(core).read_to_string(&mut said), "read")?;
        os(child.wait(), "wait")?;
        os(std::fs::remove_dir_all(dir), "clean up")?;
        Ok(said)
    }

    fn sandbox_stops_writes_network_and_signals() -> Check {
        let abi = landlock_abi().unwrap_or(0);
        let can = |since: u32| if abi >= since { "no" } else { "yes" };
        let strict = attempts(os(Sandbox::ui(false), "sandbox")?)?;
        let (write, tcp, signal) = (can(1), can(4), can(6));
        let expected = format!("write={write} dev=yes tcp={tcp} signal={signal}");
        ensure(strict == expected, || {
            format!("strict: {strict}, abi {abi}")
        })?;
        let relaxed = attempts(os(Sandbox::ui(true), "sandbox")?)?;
        let expected = format!("write=yes dev=yes tcp=yes signal={signal}");
        ensure(relaxed == expected, || format!("relaxed: {relaxed}"))
    }

    /// Той самий бінар із `--enter-helper` — дочірній процес на Rust.
    fn child_enters_only_from_the_core() -> Check {
        let me = os(std::env::current_exe(), "current_exe")?;
        let (core, ui) = os(ipc_pair(), "ipc_pair")?;
        let command = ChildCommand::new(&me).arg("--enter-helper");
        let mut child = os(command.spawn(ui), "spawn")?;
        let mut said = String::new();
        os(UnixStream::from(core).read_to_string(&mut said), "read")?;
        os(child.wait(), "wait")?;
        ensure(said == "entered, once", || format!("child said {said:?}"))?;
        // Сокет є, але створив його не батько; дескриптор є, але це не сокет; немає нічого.
        for (fd, expected) in [
            (None, "NoCore"),
            (Some("1"), "NoCore"),
            (Some("77"), "NoCore"),
        ] {
            let mut command = Command::new(&me);
            command.arg("--enter-helper").env_remove(IPC_FD_ENV);
            if let Some(fd) = fd {
                command.env(IPC_FD_ENV, fd);
            }
            let output = os(command.output(), "run helper")?;
            let said = String::from_utf8_lossy(&output.stdout).into_owned();
            ensure(said == expected, || format!("{fd:?}: {said:?}"))?;
        }
        Ok(())
    }

    fn enter_helper() -> ! {
        use std::io::Write;
        match enter_child() {
            Ok(fd) => {
                let once = enter_child().is_err() && std::env::var_os(IPC_FD_ENV).is_none();
                let said: &[u8] = if once { b"entered, once" } else { b"twice" };
                let _ = UnixStream::from(fd).write_all(said);
            }
            Err(e) => {
                let _ = write!(std::io::stdout(), "{e:?}");
            }
        }
        std::process::exit(0)
    }

    fn relative_program_is_refused() -> Check {
        let (_core, ui) = os(ipc_pair(), "ipc_pair")?;
        let r = ChildCommand::new("bash").spawn(ui);
        ensure(
            matches!(r, Err(kg_platform_linux::SpawnError::RelativeProgram)),
            || format!("{r:?}"),
        )
    }

    /// Ядро гине — UI гине теж (`PR_SET_PDEATHSIG`). Посередник — цей самий бінар із
    /// `--orphan-helper`: запускає онука з головного потоку, друкує його pid і виходить без
    /// деструкторів, тож `Drop` для `Child` онука не вб'є.
    fn child_dies_with_parent() -> Check {
        let me = os(std::env::current_exe(), "current_exe")?;
        let mut helper = os(
            Command::new(me)
                .arg("--orphan-helper")
                .stdout(Stdio::piped())
                .spawn(),
            "spawn helper",
        )?;
        let stdout = helper.stdout.take().ok_or("no helper stdout")?;
        let mut line = String::new();
        os(BufReader::new(stdout).read_line(&mut line), "read pid")?;
        let status = os(helper.wait(), "wait helper")?;
        ensure(status.success(), || format!("helper status {status:?}"))?;
        let pid: u32 = os(line.trim().parse(), "parse pid")?;

        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if !alive(pid) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        // Прибрати зупиненого онука, щоб провалений тест не лишав процесів.
        if let Some(p) = i32::try_from(pid)
            .ok()
            .and_then(rustix::process::Pid::from_raw)
        {
            let _ = rustix::process::kill_process(p, rustix::process::Signal::KILL);
        }
        Err(format!("grandchild {pid} outlived its parent"))
    }

    /// Живий (зокрема зупинений) — є в /proc і не зомбі (зомбі збирає init чи subreaper, коли встигне).
    fn alive(pid: u32) -> bool {
        match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Ok(stat) => stat
                .rsplit_once(')')
                .is_some_and(|(_, rest)| !rest.trim_start().starts_with('Z')),
            Err(_) => false,
        }
    }

    fn orphan_helper() -> ! {
        // Онук зупиняє сам себе: від EOF на IPC, коли посередник вийде, він не завершиться,
        // тож загинути може лише від PR_SET_PDEATHSIG.
        if let Ok((_core, ui)) = ipc_pair()
            && let Ok(child) = ChildCommand::new(BASH)
                .arg("-c")
                .arg(r#"kill -STOP $$"#)
                .spawn(ui)
        {
            use std::io::Write;
            let mut out = std::io::stdout();
            let _ = writeln!(out, "{}", child.id());
            let _ = out.flush();
            // exit не кличе деструкторів: ні Child::drop (kill), ні закриття `_core`.
            std::process::exit(0);
        }
        std::process::exit(1)
    }

    type Named = (&'static str, fn() -> Check);

    pub fn main() -> std::process::ExitCode {
        if std::env::args().nth(1).as_deref() == Some("--orphan-helper") {
            orphan_helper();
        }
        if std::env::args().nth(1).as_deref() == Some("--enter-helper") {
            enter_helper();
        }
        let checks: [Named; 7] = [
            (
                "child_gets_only_its_fd_and_env",
                child_gets_only_its_fd_and_env,
            ),
            ("kill_stops_a_blocked_child", kill_stops_a_blocked_child),
            ("relative_program_is_refused", relative_program_is_refused),
            ("child_dies_with_parent", child_dies_with_parent),
            (
                "child_enters_only_from_the_core",
                child_enters_only_from_the_core,
            ),
            ("child_has_no_blocked_signals", child_has_no_blocked_signals),
            (
                "sandbox_stops_writes_network_and_signals",
                sandbox_stops_writes_network_and_signals,
            ),
        ];
        let mut failed = 0;
        for (name, check) in checks {
            let mut stderr = std::io::stderr();
            use std::io::Write;
            match check() {
                Ok(()) => {
                    let _ = writeln!(stderr, "test {name} ... ok");
                }
                Err(e) => {
                    failed += 1;
                    let _ = writeln!(stderr, "test {name} ... FAILED: {e}");
                }
            }
        }
        if failed == 0 {
            std::process::ExitCode::SUCCESS
        } else {
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    linux::main()
}

#[cfg(not(target_os = "linux"))]
fn main() {}
