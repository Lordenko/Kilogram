//! Медіаклавіші проти приватного `dbus-daemon`: програвачів людини перевірка не бачить, і вони її теж.

#![cfg(target_os = "linux")]

#[cfg(test)]
#[path = "support/bus.rs"]
mod bus;

#[cfg(test)]
mod media_keys {
    use std::os::fd::AsFd;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use kg_platform_linux::dbus::conn::{BUS_NAME, BusError, Connection};
    use kg_platform_linux::dbus::wire::{Kind, Message, Value};
    use kg_platform_linux::{MEDIA_NAME, MediaKey, MediaKeys, MediaKeysError, MediaState};

    use super::bus::{Bus, STEP, wait_readable};

    const PATH: &str = "/org/mpris/MediaPlayer2";
    const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
    const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
    const PAUSED: MediaState = MediaState {
        playing: false,
        next: true,
    };

    /// Програвач у своєму потоці: віддає натиснуте, а сказане — на шину.
    struct Player {
        states: Option<mpsc::Sender<MediaState>>,
        pressed: mpsc::Receiver<MediaKey>,
        thread: Option<thread::JoinHandle<()>>,
    }

    impl Player {
        fn start(bus: &Bus) -> Self {
            let mut keys = MediaKeys::connect_at(&bus.socket, PAUSED).unwrap();
            let (states, wanted) = mpsc::channel::<MediaState>();
            let (presses, pressed) = mpsc::channel();
            let thread = thread::spawn(move || {
                loop {
                    match wanted.try_recv() {
                        Ok(state) => keys.show(state).unwrap(),
                        Err(mpsc::TryRecvError::Empty) => {}
                        Err(mpsc::TryRecvError::Disconnected) => return,
                    }
                    while let Some(key) = keys.poll().unwrap() {
                        let _ = presses.send(key);
                    }
                    wait_readable(keys.as_fd(), Duration::from_millis(5));
                }
            });
            Self {
                states: Some(states),
                pressed,
                thread: Some(thread),
            }
        }
    }

    impl Drop for Player {
        fn drop(&mut self) {
            self.states = None;
            let _ = self.thread.take().unwrap().join();
        }
    }

    fn call(
        conn: &mut Connection,
        interface: &str,
        member: &str,
        body: Vec<Value>,
    ) -> Result<Vec<Value>, BusError> {
        let owner = conn.call(
            Message::method_call(
                BUS_NAME,
                "/org/freedesktop/DBus",
                BUS_NAME,
                "GetNameOwner",
                vec![Value::Str(MEDIA_NAME.into())],
            ),
            BUS_NAME,
            STEP,
        )?;
        let [Value::Str(owner)] = owner.message.body.as_slice() else {
            panic!("no owner");
        };
        let ask = Message::method_call(MEDIA_NAME, PATH, interface, member, body);
        Ok(conn.call(ask, owner, STEP)?.message.body)
    }

    #[test]
    fn keys_reach_the_player_and_nothing_leaves_it() {
        let bus = Bus::start("media-keys");
        let player = Player::start(&bus);
        let mut other = Connection::connect(&bus.socket, STEP).unwrap();
        for (member, key) in [
            ("Play", MediaKey::Play),
            ("Pause", MediaKey::Pause),
            ("PlayPause", MediaKey::Toggle),
            ("Stop", MediaKey::Stop),
            ("Next", MediaKey::Next),
            ("Previous", MediaKey::Previous),
        ] {
            assert_eq!(call(&mut other, PLAYER, member, vec![]), Ok(vec![]));
            assert_eq!(player.pressed.recv_timeout(STEP), Ok(key));
        }
        // Чужа програма ні відкриває файлів, ні перемотує, ні міняє гучності.
        let uri = vec![Value::Str("file:///etc/passwd".into())];
        assert_eq!(
            call(&mut other, PLAYER, "OpenUri", uri),
            Err(BusError::Call)
        );
        let seek = vec![Value::I64(5)];
        assert_eq!(call(&mut other, PLAYER, "Seek", seek), Err(BusError::Call));
        let set = vec![
            Value::Str(PLAYER.into()),
            Value::Str("Volume".into()),
            Value::Variant(Box::new(Value::Double(0))),
        ];
        assert_eq!(
            call(&mut other, PROPERTIES, "Set", set),
            Err(BusError::Call)
        );

        let all = vec![Value::Str(PLAYER.into())];
        let all = call(&mut other, PROPERTIES, "GetAll", all).unwrap();
        let said = format!("{all:?}");
        assert!(said.contains("Paused") && said.contains("NoTrack"));
        for word in ["xesam", "title", "artist", "length", "artUrl", "url"] {
            assert!(!said.contains(word), "{word}: {said}");
        }
        let get = |name: &str| vec![Value::Str(PLAYER.into()), Value::Str(name.into())];
        let next = call(&mut other, PROPERTIES, "Get", get("CanGoNext"));
        let yes = Value::Variant(Box::new(Value::Bool(true)));
        assert_eq!(next, Ok(vec![yes]));
        let nothing = call(&mut other, PROPERTIES, "Get", get("Title"));
        assert_eq!(nothing, Err(BusError::Call));
        let xml = call(
            &mut other,
            "org.freedesktop.DBus.Introspectable",
            "Introspect",
            vec![],
        );
        assert!(matches!(xml.unwrap().as_slice(), [Value::Str(xml)] if xml.contains(PLAYER)));
        assert!(player.pressed.try_recv().is_err());
    }

    /// Зміна доходить до тих, хто слухає, а разом із програвачем зникає й ім'я.
    #[test]
    fn a_change_is_heard_and_the_name_is_gone_with_the_music() {
        let bus = Bus::start("media-state");
        let player = Player::start(&bus);
        let taken = MediaKeys::connect_at(&bus.socket, PAUSED).unwrap_err();
        assert_eq!(taken, MediaKeysError::Taken);
        let mut other = Connection::connect(&bus.socket, STEP).unwrap();
        let rule = "type='signal',interface='org.freedesktop.DBus.Properties'";
        let listen = Message::method_call(
            BUS_NAME,
            "/org/freedesktop/DBus",
            BUS_NAME,
            "AddMatch",
            vec![Value::Str(rule.into())],
        );
        other.call(listen, BUS_NAME, STEP).unwrap();
        let playing = MediaState {
            playing: true,
            ..PAUSED
        };
        player.states.as_ref().unwrap().send(playing).unwrap();
        let heard = loop {
            match other.receive().unwrap() {
                Some(got) if got.message.member() == Some("PropertiesChanged") => {
                    break got.message;
                }
                Some(_) => {}
                None => assert!(wait_readable(other.as_fd(), STEP)),
            }
        };
        assert_eq!(heard.kind, Kind::Signal);
        assert!(format!("{:?}", heard.body).contains("Playing"));
        drop(player);
        let gone = call(&mut other, PLAYER, "Play", vec![]);
        assert_eq!(gone, Err(BusError::NoOwner));
    }
}
