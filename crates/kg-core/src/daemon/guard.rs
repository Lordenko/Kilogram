//! Екран безпеки очима головного потоку: паролі, межа невдалих спроб, пристрої, хмарний пароль.

use std::time::Duration;

use kg_ipc::{Device, DeviceRefusal, GuardAsk, GuardDone, GuardNews, GuardRefusal, Link, ToUi};
use kg_vault::{ERASE_AFTER_MAX, ERASE_AFTER_MIN, Event, Halt};

use super::{Daemon, Screen, Stage, after};
use crate::guard::{Deed, Failed};
use crate::keeper::Task;
use crate::net::{DeviceAsk, Order};
use crate::process::Fatal;

/// Що ядро знає для екрана безпеки. Після блокування лишаються тільки `halt` і `erase_after`.
pub(super) struct Safety {
    /// Чим блокування спиняє дію з паролем (`AUDIT.md` S162).
    halt: Halt,
    /// Дія, якої сховище ще не взяло, і чи виконує воно якусь.
    deed: Option<Box<Deed>>,
    busy: bool,
    /// Межа невдалих спроб, якої сховище ще не взяло, і та, що діє.
    wanted: Option<Option<u32>>,
    pub(super) erase_after: Option<u32>,
    devices: Option<Vec<Device>>,
    /// Чи чекає UI на список або на дію з пристроєм: по одному, інакше зламаний UI засипав би
    /// сервер від імені людини.
    listing: bool,
    acting: bool,
    /// Чи немає хмарного пароля; `None` — сервер ще не сказав.
    missing: Option<bool>,
    /// Чи час про нього нагадати.
    pub(super) reminds: bool,
}

impl Safety {
    pub(super) const fn new(halt: Halt) -> Self {
        Self {
            halt,
            deed: None,
            busy: false,
            wanted: None,
            erase_after: None,
            devices: None,
            listing: false,
            acting: false,
            missing: None,
            reminds: false,
        }
    }

    /// Профіль закривають: дію кинути, а нову межу віддати, як і решту обраного.
    pub(super) fn close(&mut self) -> Option<Task> {
        self.halt.set(true);
        self.deed = None;
        self.busy = false;
        self.wanted.take().map(Task::SetEraseAfter)
    }

    /// Акаунта в мережі більше немає.
    pub(super) fn forget_account(&mut self) {
        self.devices = None;
        self.listing = false;
        self.acting = false;
        self.missing = None;
    }

    /// Наступне завдання сховищу.
    pub(super) fn next(&mut self) -> Option<Task> {
        if let Some(deed) = self.deed.take() {
            return Some(Task::Guard(deed));
        }
        self.wanted.take().map(Task::SetEraseAfter)
    }
}

fn shown(erase_after: Option<u32>) -> GuardNews {
    GuardNews::ErasesAfter(erase_after.and_then(|n| u8::try_from(n).ok()).unwrap_or(0))
}

impl Daemon {
    pub(super) fn guard(&mut self, ask: GuardAsk<'_>) -> Result<(), Fatal> {
        // Запізніле: профіль уже закривають.
        if self.screen != Screen::Session || self.in_force.is_none() {
            return Ok(());
        }
        if let Some(deed) = Deed::new(&ask, &self.arena) {
            return match deed {
                Ok(_) if self.safety.busy => self.refuse_deed(GuardRefusal::Failed),
                Ok(deed) => {
                    self.safety.busy = true;
                    self.safety.deed = Some(Box::new(deed));
                    self.save_wanted()
                }
                Err(why) => self.refuse_deed(why),
            };
        }
        match ask {
            GuardAsk::EraseAfter(times) => {
                let after = Some(u32::from(times)).filter(|n| *n != 0);
                if after.is_some_and(|n| !(ERASE_AFTER_MIN..=ERASE_AFTER_MAX).contains(&n)) {
                    return self.ui_lost();
                }
                self.safety.wanted = Some(after);
                self.save_wanted()
            }
            GuardAsk::Devices => self.ask_devices(DeviceAsk::List),
            // Нуль — цей пристрій: для нього є вихід з акаунта.
            GuardAsk::EndDevice(0) | GuardAsk::ConfirmDevice(0) => Ok(()),
            GuardAsk::EndDevice(id) => self.ask_devices(DeviceAsk::End(id)),
            GuardAsk::ConfirmDevice(id) => self.ask_devices(DeviceAsk::Confirm(id)),
            GuardAsk::EndOthers => self.ask_devices(DeviceAsk::EndOthers),
            GuardAsk::RemindLater if self.safety.reminds => {
                self.safety.reminds = false;
                self.keeper.send(Task::RemindLater)?;
                self.tell_two_factor()
            }
            _ => Ok(()),
        }
    }

    fn ask_devices(&mut self, ask: DeviceAsk) -> Result<(), Fatal> {
        if !matches!(self.stage, Stage::Account(_)) || self.desk.epoch.is_none() {
            return Ok(());
        }
        if ask == DeviceAsk::List {
            // На цей список уже чекають: він і буде відповіддю.
            if !std::mem::replace(&mut self.safety.listing, true) {
                self.net.order(Order::Devices(ask));
            }
            return Ok(());
        }
        let why = if self.link != Link::Online {
            DeviceRefusal::Offline
        } else if self.safety.acting {
            DeviceRefusal::TooMany
        } else {
            self.safety.acting = true;
            self.net.order(Order::Devices(ask));
            return Ok(());
        };
        self.tell(&ToUi::Guard(GuardNews::DeviceRefused { why, wait: 0 }))
    }

    /// Сховище виконало дію чи відмовило.
    pub(super) fn guarded(&mut self, done: Result<(GuardDone, bool), Failed>) -> Result<(), Fatal> {
        self.asked = false;
        self.safety.busy = false;
        let Failed { why, erase, wait } = match done {
            Ok((what, old_left)) => {
                self.wait_until = None;
                self.save_wanted()?;
                if self.in_force.is_none() {
                    return Ok(());
                }
                return self.tell(&ToUi::Guard(GuardNews::Done { what, old_left }));
            }
            Err(failed) => failed,
        };
        // Екран блокування мусить знати про паузу, хоч би профіль уже й закривали.
        if wait > Duration::ZERO {
            self.wait_until = after(wait);
        }
        if erase {
            return self.step(Event::CheckFailed { erase });
        }
        self.save_wanted()?;
        if self.in_force.is_none() {
            return Ok(());
        }
        self.refuse_deed(why)
    }

    fn refuse_deed(&mut self, why: GuardRefusal) -> Result<(), Fatal> {
        let wait_ms = self.wait_ms();
        self.tell(&ToUi::Guard(GuardNews::Refused { why, wait_ms }))
    }

    pub(super) fn erases_after(&mut self, after: Option<u32>) -> Result<(), Fatal> {
        self.asked = false;
        self.safety.erase_after = after;
        let stale = self.safety.wanted.is_some();
        self.save_wanted()?;
        if stale || self.in_force.is_none() {
            return Ok(());
        }
        self.tell(&ToUi::Guard(shown(after)))
    }

    pub(super) fn devices(&mut self, devices: Vec<Device>) -> Result<(), Fatal> {
        self.safety.listing = false;
        self.safety.acting = false;
        let news = ToUi::Guard(GuardNews::Devices(devices.clone()));
        self.safety.devices = Some(devices);
        self.tell(&news)
    }

    pub(super) fn devices_refused(&mut self, why: DeviceRefusal, wait: u32) -> Result<(), Fatal> {
        self.safety.listing = false;
        self.safety.acting = false;
        self.tell(&ToUi::Guard(GuardNews::DeviceRefused { why, wait }))
    }

    pub(super) fn two_factor(&mut self, missing: bool) -> Result<(), Fatal> {
        self.safety.missing = Some(missing);
        self.tell_two_factor()
    }

    fn tell_two_factor(&mut self) -> Result<(), Fatal> {
        let Some(missing) = self.safety.missing else {
            return Ok(());
        };
        let remind = missing && self.safety.reminds;
        self.tell(&ToUi::Guard(GuardNews::TwoFactor { missing, remind }))
    }

    /// Новому екрану — те, що вже відомо.
    pub(super) fn greet_safety(&mut self) -> Result<(), Fatal> {
        self.tell(&ToUi::Guard(shown(self.safety.erase_after)))?;
        if let Some(devices) = &self.safety.devices {
            let news = GuardNews::Devices(devices.clone());
            self.tell(&ToUi::Guard(news))?;
        }
        self.tell_two_factor()
    }
}
