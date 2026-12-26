//! Музика й медіаклавіші: що про неї знає сесійна шина і що з неї приходить (`ARCHITECTURE.md`
//! §1.19). Сама музика — у програвачі, з'єднання з шиною — у потоці [`Keys`].

use kg_platform_linux::MediaState;

use super::{Daemon, Fatal};
use crate::dialog;
use crate::keys::Keys;
use crate::mailbox::Closed;

/// Що сказано шині.
#[derive(Default)]
pub(super) struct Keyboard {
    keys: Option<Keys>,
    told: Option<MediaState>,
}

impl Keyboard {
    pub(super) const fn keys(&self) -> Option<&Keys> {
        self.keys.as_ref()
    }

    fn show(&mut self, state: Option<MediaState>) {
        if self.told == state {
            return;
        }
        self.told = state;
        if state.is_some() && self.keys.is_none() {
            // Потоку не запустити — музика грає й без клавіш.
            self.keys = Keys::start(dialog::bus()).ok();
        }
        match (&self.keys, state) {
            (Some(keys), Some(state)) => keys.show(state),
            (Some(keys), None) => keys.clear(),
            (None, _) => {}
        }
    }
}

impl Daemon {
    /// Каже шині, що з музикою, і робить, що натиснули.
    pub(super) fn serve_keys(&mut self) -> Result<(), Fatal> {
        loop {
            match self.keyboard.keys().map(Keys::next) {
                // Під час розмови клавіша гарнітури — не про музику. Діяльністю людини натиск не є:
                // його шле й чужа програма.
                Some(Ok(Some(key))) if !self.talk.is_on() => {
                    self.player.press(key);
                    self.act()?;
                }
                Some(Ok(Some(_))) => {}
                Some(Err(Closed)) => {
                    self.keyboard = Keyboard::default();
                    break;
                }
                Some(Ok(None)) | None => break,
            }
        }
        self.keyboard.show(self.player.keys());
        Ok(())
    }

    /// Профіль закривають: на шині не лишається й імені.
    pub(super) fn hush_keys(&mut self) {
        self.keyboard.show(None);
    }
}
