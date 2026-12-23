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

    use super::bus::{Bus, STEP, wait_readable};
    use super::fake_notify::{Asked, FakeNotify};

    const MESSAGE: Note<'_> = Note {
        title: "Нове\nповідомлення",
        body: "",
        call: false,
        loud: true,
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
            loud: false,
        };
        assert_eq!(notifier.show(&call, id), Ok(id));
        assert_eq!(service.next(), shown(id, "Оля", "Вхідний дзвінок", 2));

        // Чуже сповіщення — не наша справа.
        service.closed(99, 2);
        service.open(99);
        service.open(id);
        assert_eq!(next(&mut notifier), Ok(NoteEvent::Opened(id)));
        service.closed(id, 2);
        assert_eq!(next(&mut notifier), Ok(NoteEvent::Gone(id)));

        // Історію вміє чистити лише dunst.
        let id = notifier.show(&MESSAGE, 0).unwrap();
        assert!(matches!(service.next(), Asked::Show { .. }));
        notifier.close(id).unwrap();
        notifier.close(9).unwrap();
        assert_eq!(service.next(), Asked::Close(id));
        assert_eq!(service.next(), Asked::Close(9));
    }

    #[test]
    fn dunst_forgets_the_closed() {
        let bus = Bus::start("notify-dunst");
        let service = FakeNotify::start(&bus.socket, "dunst");
        let mut notifier = Notifier::connect_at(&bus.socket).unwrap();
        for _ in 0..2 {
            notifier.show(&MESSAGE, 0).unwrap();
            assert!(matches!(service.next(), Asked::Show { .. }));
        }
        // Вийшов час: на екрані його вже немає, а в історії dunst воно лишилось би.
        service.closed(1, 1);
        assert_eq!(next(&mut notifier), Ok(NoteEvent::Gone(1)));
        assert_eq!(service.next(), Asked::Forget(1));
        // Попросити й одразу піти: прохання мусять дійти й тоді.
        notifier.close(2).unwrap();
        drop(notifier);
        assert_eq!(service.next(), Asked::Close(2));
        assert_eq!(service.next(), Asked::Forget(2));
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
