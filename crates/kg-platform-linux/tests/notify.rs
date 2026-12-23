//! Сповіщення проти приватного `dbus-daemon` і підставної програми на ньому: на екрані людини
//! нічого не з'являється.

#![cfg(target_os = "linux")]

#[cfg(test)]
#[path = "support/bus.rs"]
mod bus;
#[cfg(test)]
#[path = "support/fake_notify.rs"]
mod fake_notify;

// У модулі cfg(test): дозволи clippy.toml для тестів (unwrap, panic) діють лише тут.
#[cfg(test)]
mod notify {
    use std::os::fd::AsFd;
    use std::time::{Duration, Instant};

    use kg_platform_linux::{Note, NoteEvent, Notifier, NotifyError};

    use super::fake_notify::{Asked, Bus, FakeNotify, STEP, wait_readable};

    const MESSAGE: Note<'_> = Note {
        title: "Нове\nповідомлення",
        body: "",
        call: false,
    };

    fn next(notifier: &mut Notifier) -> Result<NoteEvent, NotifyError> {
        let deadline = Instant::now() + STEP;
        while Instant::now() < deadline {
            if let Some(event) = notifier.poll()? {
                return Ok(event);
            }
            if !notifier.has_buffered() {
                wait_readable(notifier.as_fd(), Duration::from_millis(20));
            }
        }
        panic!("the notification service is silent");
    }

    #[test]
    fn a_note_is_shown_replaced_and_closed() {
        let bus = Bus::start("notify-other");
        let service = FakeNotify::start(&bus.socket, "other");
        let mut notifier = Notifier::connect_at(&bus.socket).unwrap();
        let id = notifier.show(&MESSAGE, 0).unwrap();
        let shown = |replaces, title: &str, body: &str, urgency| Asked::Show {
            id,
            replaces,
            title: title.into(),
            body: body.into(),
            urgency,
        };
        assert_eq!(service.next(), shown(0, "Нове повідомлення", "", 1));
        let call = Note {
            title: "Оля",
            body: "Вхідний дзвінок",
            call: true,
        };
        assert_eq!(notifier.show(&call, id), Ok(id));
        assert_eq!(service.next(), shown(id, "Оля", "Вхідний дзвінок", 2));

        // Час вийшов — воно ще в історії, і про це не кажемо.
        service.closed(id, 1);
        service.open(id);
        assert_eq!(next(&mut notifier), Ok(NoteEvent::Opened(id)));
        service.closed(id, 2);
        assert_eq!(next(&mut notifier), Ok(NoteEvent::Dismissed(id)));

        notifier.close(id).unwrap();
        assert_eq!(service.next(), Asked::Close(id));
        // Чужої історії лише dunst і вміє торкатись.
        notifier.close(9).unwrap();
        assert_eq!(service.next(), Asked::Close(9));
    }

    #[test]
    fn dunst_forgets_the_closed() {
        let bus = Bus::start("notify-dunst");
        let service = FakeNotify::start(&bus.socket, "dunst");
        let mut notifier = Notifier::connect_at(&bus.socket).unwrap();
        notifier.close(3).unwrap();
        assert_eq!(service.next(), Asked::Close(3));
        assert_eq!(service.next(), Asked::Forget(3));
    }

    #[test]
    fn a_service_that_left_is_noticed() {
        let bus = Bus::start("notify-gone");
        assert_eq!(
            Notifier::connect_at(&bus.socket).err(),
            Some(NotifyError::Unavailable)
        );
        let service = FakeNotify::start(&bus.socket, "dunst");
        let mut notifier = Notifier::connect_at(&bus.socket).unwrap();
        drop(service);
        assert_eq!(next(&mut notifier), Err(NotifyError::OwnerChanged));
    }
}
