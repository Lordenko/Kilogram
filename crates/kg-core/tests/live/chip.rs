//! Сховище, прив'язане до чипа (`AUDIT.md` D17), — з емулятором `swtpm`. Справжнього чипа сценарій
//! не чіпає: замість нього — псевдотермінал.

use std::process::{ChildStdin, ChildStdout};

use super::guard::deed;
use super::*;

/// Досить лише з чипом: без нього пароль — від 12 символів.
const SHORT: &str = "8 букв!!";
const DURESS: &str = "примус 8";

struct Chip {
    process: Child,
    /// `None` — лише коли прибираємо: кінець вводу каже помічникові спинити й емулятор.
    to: Option<ChildStdin>,
    from: BufReader<ChildStdout>,
    device: String,
}

impl Drop for Chip {
    fn drop(&mut self) {
        self.to = None;
        let _ = self.process.wait();
    }
}

impl Chip {
    fn start(base: &Path) -> Self {
        let mut process = Command::new("python3")
            .args(["-I", "-c", include_str!("chip.py")])
            .arg(base.join("chip"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let to = process.stdin.take();
        let from = BufReader::new(process.stdout.take().unwrap());
        let mut chip = Self {
            process,
            to,
            from,
            device: String::new(),
        };
        chip.device = chip.line();
        assert!(chip.device.starts_with("/dev/pts/"), "{}", chip.device);
        chip
    }

    fn line(&mut self) -> String {
        let mut line = String::new();
        self.from.read_line(&mut line).unwrap();
        line.trim_end().to_owned()
    }

    fn say(&mut self, what: &str) {
        writeln!(self.to.as_mut().unwrap(), "{what}").unwrap();
        assert_eq!(self.line(), "ok");
    }

    /// Ядро, для якого цей чип — єдиний.
    fn core(&self, base: &Path) -> Core {
        let mut command = command(base);
        command.env("KG_DEV_CHIP", &self.device);
        Core::start_as(base, command)
    }
}

pub fn run(base: &Path) {
    let begin = Instant::now();
    let done = |what: &str| println!("{:>7.2?}  {what}", begin.elapsed());
    let there = |name: &str| Command::new(name).arg("--version").output().is_ok();
    if !there("swtpm") {
        println!("    chip: немає swtpm, сценарій пропущено");
        return;
    }
    let mut chip = Chip::start(base);
    let core = chip.core(base);

    let mut setup = core.ui();
    setup.expect("setup");
    assert_eq!(setup.expect("chip"), "8 0");
    setup.say(&format!("create 1 {SHORT}"));
    assert!(setup.expect("refused").starts_with("TooShort"));
    setup.say(&format!("create-bound 1 {SHORT}"));
    let mut session = core.ui_from("hello", CREATION);
    session.expect("session");
    done("a chip allows a shorter password");

    let mut screen = lock(&core, session);
    screen.say("unlock 7 букв!!");
    assert!(screen.expect("refused").starts_with("WrongPassword"));
    // Чип мовчить: сховище ціле, і починати спочатку не пропонують.
    chip.say("mute");
    screen.say(&format!("unlock {SHORT}"));
    assert!(screen.expect("refused").starts_with("Chip "));
    screen.say("start-over");
    chip.say("speak");
    let screen = {
        screen.say(&format!("unlock {SHORT}"));
        let mut session = core.ui();
        session.expect("session");
        screen.assert_dead();
        lock(&core, session)
    };
    done("a silent chip only refuses");

    drop((screen, core));
    let core = chip.core(base);
    let mut screen = core.ui();
    screen.expect("locked");
    screen.say(&format!("unlock {SHORT}"));
    let mut session = core.ui();
    session.expect("session");
    let duress = format!("add-duress {SHORT}/{DURESS}");
    session = deed(&core, session, &duress, "done DuressAdded false");
    let mut screen = lock(&core, session);
    screen.say(&format!("unlock {DURESS}"));
    let mut setup = core.ui();
    setup.expect("setup");
    assert_eq!(files(base), [".lock"], "duress left files");
    assert_eq!(
        setup.expect("chip"),
        "8 0",
        "duress left a place in the chip"
    );
    done("duress erases, and its place in the chip is free");

    setup.say(&format!("create-bound 1 {SHORT}"));
    let mut session = core.ui_from("hello", CREATION);
    session.expect("session");
    let mut screen = lock(&core, session);
    chip.say("replace");
    screen.say(&format!("unlock {SHORT}"));
    assert!(screen.expect("refused").starts_with("ChipGone"));
    screen.say("start-over");
    let mut setup = core.ui();
    setup.expect("setup");
    done("a replaced chip says so and lets start over");

    setup.expect("chip");
    setup.say(&format!("create-bound 1 {SHORT}"));
    let mut session = core.ui_from("hello", CREATION);
    session.expect("session");
    drop((session, core));
    // Каталог видалили руками: місця в чипі лишились без сховища.
    std::fs::remove_dir_all(base.join("data")).unwrap();
    let core = chip.core(base);
    let mut setup = core.ui();
    setup.expect("setup");
    // Одне — під ключ сховища, друге — під ключі секретних чатів.
    assert_eq!(setup.expect("chip"), "8 2");
    // Згода — на інше число місць: не чіпаємо жодного.
    setup.say("free-chip 1");
    assert_eq!(setup.expect("chip"), "8 2");
    setup.say("free-chip 2");
    assert_eq!(setup.expect("chip"), "8 0");
    done("places left by a deleted vault can be freed");
}
