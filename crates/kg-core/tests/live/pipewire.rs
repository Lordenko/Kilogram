//! Приватний PipeWire з однією віртуальною картою: що грають у неї, те вона й записує. `WirePlumber`
//! тут — лише правила з'єднання: ні мікрофона, ні динаміків людини він не бачить.
//!
//! Такий самий є в `tests/calls.rs`; звести їх в один — `AUDIT.md` D141.

use super::*;

const SERVER: &str = r#"
context.properties = { core.daemon = true core.name = pipewire-0 support.dbus = false log.level = 0 }
context.spa-libs = { audio.convert.* = audioconvert/libspa-audioconvert support.* = support/libspa-support }
context.modules = [
  { name = libpipewire-module-protocol-native }
  { name = libpipewire-module-access }
  { name = libpipewire-module-spa-node-factory }
  { name = libpipewire-module-client-node }
  { name = libpipewire-module-adapter }
  { name = libpipewire-module-link-factory }
  { name = libpipewire-module-metadata }
]
context.objects = [
  { factory = spa-node-factory args = {
      factory.name = support.node.driver node.name = clock priority.driver = 20000 } }
  { factory = adapter args = {
      factory.name = support.null-audio-sink node.name = card media.class = Audio/Duplex
      audio.position = [ MONO ] object.linger = true } }
]
"#;

pub struct PipeWire {
    pub dir: PathBuf,
    server: Child,
    manager: Child,
}

pub fn within(what: &str, mut ready: impl FnMut() -> bool) {
    let begin = Instant::now();
    while !ready() {
        assert!(begin.elapsed() < LIMIT, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

impl PipeWire {
    /// `None` — тут його немає або він застарий для нас: `pw-cat` без `--raw` звуку з каналу не бере.
    /// `name` — чий він: сценарії йдуть разом в одному процесі.
    pub fn start(name: &str) -> Option<Self> {
        let tools = ["pipewire", "wireplumber", "pw-link", "pw-cat"];
        let there = |name: &str| Path::new("/usr/bin").join(name).exists();
        let help = Command::new("/usr/bin/pw-cat").arg("--help").output();
        let help = help.map(|help| String::from_utf8_lossy(&help.stdout).contains("--raw"));
        if !tools.into_iter().all(there) || !help.unwrap_or(false) {
            return None;
        }
        // Не в каталозі сценарію: ім'я сокета там завдовге.
        let dir = PathBuf::from(format!("/tmp/kg-{name}-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let config = dir.join("server.conf");
        std::fs::write(&config, SERVER).unwrap();
        let server = Command::new("/usr/bin/pipewire")
            .arg("-c")
            .arg(&config)
            .env("XDG_RUNTIME_DIR", &dir)
            .spawn()
            .unwrap();
        within("no pipewire socket", || dir.join("pipewire-0").exists());
        let manager = Command::new("/usr/bin/wireplumber")
            .args(["-p", "policy"])
            .env("XDG_RUNTIME_DIR", &dir)
            .env("DBUS_SESSION_BUS_ADDRESS", "disabled:")
            .env("XDG_STATE_HOME", dir.join("state"))
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pipewire = Self {
            dir,
            server,
            manager,
        };
        within("no sound card", || pipewire.links("-o").contains("card:"));
        Some(pipewire)
    }

    fn links(&self, what: &str) -> String {
        // Без межі `pw-link` чекає на мертвий сервер вічно.
        let command = Command::new("/usr/bin/timeout")
            .args(["2", "/usr/bin/pw-link", what])
            .env("XDG_RUNTIME_DIR", &self.dir)
            .output();
        String::from_utf8(command.unwrap().stdout).unwrap()
    }

    fn linked(&self, port: &str, way: &str) -> usize {
        let links = self.links("-l");
        let mut lines = links.lines().skip_while(|line| *line != port).skip(1);
        let ours = lines.by_ref().take_while(|line| line.starts_with(' '));
        ours.filter(|line| line.contains(way)).count()
    }

    /// Скільки потоків грають у карту.
    pub fn players(&self) -> usize {
        self.linked("card:playback_MONO", "|<-")
    }

    /// Скільки потоків її слухають.
    pub fn listeners(&self) -> usize {
        self.linked("card:capture_MONO", "|->")
    }

    /// Програма, що грає чи слухає сама.
    pub fn command(&self, name: &str) -> Command {
        let mut command = Command::new(Path::new("/usr/bin").join(name));
        command.env("XDG_RUNTIME_DIR", &self.dir);
        command
    }

    pub fn stop(&mut self) {
        for child in [&mut self.manager, &mut self.server] {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for PipeWire {
    fn drop(&mut self) {
        self.stop();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
