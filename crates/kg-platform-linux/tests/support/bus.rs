//! Приватний `dbus-daemon` для тестів. Файл спільний: `fake_logind.rs` і `fake_portal.rs`.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::Duration;

use rustix::event::{PollFd, PollFlags, Timespec, poll};

pub const STEP: Duration = Duration::from_secs(5);

/// Приватна шина в тимчасовому каталозі; гине разом зі значенням.
pub struct Bus {
    daemon: Child,
    /// Відкритий до кінця: його успадковує все, що запускає шина, а обірваний pipe валив би
    /// підставну службу на першому ж рядку виводу.
    _stdout: BufReader<ChildStdout>,
    dir: PathBuf,
    pub socket: PathBuf,
}

impl Bus {
    pub fn start(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("kg-dbus-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let socket = dir.join("bus");
        // Не `--session`: та шина запускала б служби хоста, зокрема справжній портал із
        // діалогом на екрані. Тут запускається лише те, що тест поклав у `services`.
        let services = dir.join("services");
        std::fs::create_dir(&services).unwrap();
        let config = dir.join("bus.conf");
        std::fs::write(
            &config,
            format!(
                "<busconfig><type>session</type><listen>unix:path={}</listen>\
                 <servicedir>{}</servicedir><policy context=\"default\">\
                 <allow send_destination=\"*\" eavesdrop=\"true\"/><allow eavesdrop=\"true\"/>\
                 <allow own=\"*\"/></policy></busconfig>",
                socket.display(),
                services.display()
            ),
        )
        .unwrap();
        let mut daemon = Command::new("dbus-daemon")
            .args(["--nofork", "--nopidfile", "--print-address=1"])
            .arg(format!("--config-file={}", config.display()))
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("dbus-daemon is required for these tests");
        // Адреса в stdout — знак, що сокет уже слухає.
        let mut line = String::new();
        let mut stdout = BufReader::new(daemon.stdout.take().unwrap());
        stdout.read_line(&mut line).unwrap();
        assert!(line.starts_with("unix:path="), "{line}");
        Self {
            daemon,
            _stdout: stdout,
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

pub fn wait_readable(fd: std::os::fd::BorrowedFd<'_>, d: Duration) -> bool {
    let ts = Timespec::try_from(d).unwrap();
    let mut pfd = [PollFd::new(&fd, PollFlags::IN)];
    poll(&mut pfd, Some(&ts)).unwrap() > 0
}
