//! Екран безпеки очима головного потоку: паролі, межа невдалих спроб, пристрої, хмарний пароль.

use std::time::Duration;

use kg_ipc::{Device, DeviceRefusal, GuardAsk, GuardDone, GuardNews, GuardRefusal, Link, ToUi};
use kg_platform::PepperKind;
use kg_vault::{ERASE_AFTER_MAX, ERASE_AFTER_MIN, Event, Halt};

use super::{Daemon, Screen, Stage, after};
use crate::guard::{Deed, Failed, limit};
use crate::keeper::Task;
use crate::net::{Act, DeviceAsk};
use crate::process::Fatal;

/// Що ядро знає для екрана безпеки про сам профіль. Після блокування лишаються тільки `halt` і
/// `erase_after`.
pub(super) struct Safety {
    /// Чим блокування спиняє дію з паролем (`AUDIT.md` S162).
    halt: Halt,
    /// Дія, якої сховище ще не взяло, і чи виконує воно якусь.
    deed: Option<Box<Deed>>,
    busy: bool,
    /// Межа невдалих спроб, якої сховище ще не взяло, і та, що діє.
    wanted: Option<Option<u32>>,
    pub(super) erase_after: Option<u32>,
    /// Послаблена межа, яку сховище записує разом із перевіркою пароля.
    weaker: Option<u32>,
    /// Що сказати свіжому вікну: пароль лишився в попередньому (`AUDIT.md` S164).
    outcome: Option<GuardNews>,
    /// Чи час нагадати про хмарний пароль.
    pub(super) reminds: bool,
}

/// Те саме про один акаунт.
#[derive(Default)]
pub(super) struct Known {
    devices: Option<Vec<Device>>,
    /// Чи чекає UI на список або на дію з пристроєм: по одному, інакше зламаний UI засипав би
    /// сервер від імені людини.
    listing: bool,
    acting: bool,
    /// Те саме про приватність.
    pub(super) settling: bool,
    /// Чи немає хмарного пароля; `None` — сервер ще не сказав.
    missing: Option<bool>,
}

impl Known {
    /// Чи є вхід, якого ніхто не підтвердив.
    pub(super) fn alarms(&self) -> bool {
        let new = |device: &Device| device.unconfirmed && !device.current;
        self.devices.iter().flatten().any(new)
    }
}

impl Safety {
    pub(super) const fn new(halt: Halt) -> Self {
        Self {
            halt,
            deed: None,
            busy: false,
            wanted: None,
            erase_after: None,
            weaker: None,
            outcome: None,
            reminds: false,
        }
    }

    /// Профіль закривають: дію кинути, а нову межу віддати, як і решту обраного.
    pub(super) fn close(&mut self) -> Option<Task> {
        self.halt.set(true);
        self.deed = None;
        self.busy = false;
        self.outcome = None;
        self.wanted.take().map(Task::SetEraseAfter)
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
        if let GuardAsk::EraseAfter { times, .. } = ask {
            let after = limit(times);
            if after.is_some_and(|n| !(ERASE_AFTER_MIN..=ERASE_AFTER_MAX).contains(&n)) {
                return self.ui_lost();
            }
            self.safety.weaker = after;
        }
        let pepper = self.session.as_ref().map_or(PepperKind::None, |s| s.pepper);
        if let Some(deed) = Deed::new(&ask, &self.arena, pepper) {
            return match deed {
                Ok(_) if matches!(ask, GuardAsk::Reserve { .. }) && self.has_reserve() => {
                    self.refuse_deed(GuardRefusal::Unavailable)
                }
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
            // Послабити її так не вийде: сховище лишить ту, що діє, і відповідь скаже про це.
            GuardAsk::EraseAfter { times, .. } => {
                self.safety.wanted = Some(limit(times));
                self.save_wanted()
            }
            GuardAsk::Left => self.renew_ui(Some(GuardNews::Refused {
                why: GuardRefusal::Closed,
                wait_ms: 0,
            })),
            GuardAsk::Switch(slot) => self.switch(slot),
            GuardAsk::AddAccount => self.add_account(),
            GuardAsk::Arrived => {
                self.arriving = self.arriving.saturating_sub(1);
                self.open_noted()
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
        if !matches!(self.me.stage, Stage::Account(_)) || self.me.desk.epoch.is_none() {
            return Ok(());
        }
        if ask == DeviceAsk::List {
            // На цей список уже чекають: він і буде відповіддю.
            if !std::mem::replace(&mut self.me.known.listing, true) {
                self.net.at(self.me.seat, Act::Devices(ask));
            }
            return Ok(());
        }
        let why = if self.me.link != Link::Online {
            DeviceRefusal::Offline
        } else if self.me.known.acting {
            DeviceRefusal::TooMany
        } else {
            self.me.known.acting = true;
            self.net.at(self.me.seat, Act::Devices(ask));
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
                if what == GuardDone::LimitChanged {
                    self.safety.erase_after = self.safety.weaker;
                }
                self.renew_ui(Some(GuardNews::Done { what, old_left }))?;
                return if what == GuardDone::ReserveReady {
                    self.enter(true, None)
                } else {
                    Ok(())
                };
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
        let news = ToUi::Guard(GuardNews::Devices(devices.clone()));
        let alarmed = self.me.known.alarms();
        (self.me.known.listing, self.me.known.acting) = (false, false);
        self.me.known.devices = Some(devices);
        self.stale |= self.me.known.alarms() != alarmed;
        self.tell(&news)
    }

    pub(super) fn devices_refused(&mut self, why: DeviceRefusal, wait: u32) -> Result<(), Fatal> {
        (self.me.known.listing, self.me.known.acting) = (false, false);
        self.tell(&ToUi::Guard(GuardNews::DeviceRefused { why, wait }))
    }

    pub(super) fn two_factor(&mut self, missing: bool) -> Result<(), Fatal> {
        self.me.known.missing = Some(missing);
        self.tell_two_factor()
    }

    fn tell_two_factor(&mut self) -> Result<(), Fatal> {
        let Some(missing) = self.me.known.missing else {
            return Ok(());
        };
        let remind = missing && self.safety.reminds;
        self.tell(&ToUi::Guard(GuardNews::TwoFactor { missing, remind }))
    }

    /// Новому екрану — межу невдалих спроб.
    pub(super) fn greet_safety(&mut self) -> Result<(), Fatal> {
        self.tell(&ToUi::Guard(shown(self.safety.erase_after)))
    }

    /// Свіжий процес на місці того, в якому набирали пароль. Рядків у купі Dart не стерти, а
    /// профіль відкрито годинами: пароль дістався б тому, хто за цей час зламає UI чи вилучить
    /// диск зі сторінкою, що пішла у swap (`AUDIT.md` S164).
    pub(super) fn renew_ui(&mut self, outcome: Option<GuardNews>) -> Result<(), Fatal> {
        self.safety.outcome = outcome;
        self.end_dialog();
        // Свіже вікно файла дизайну не просило.
        self.design_pick = None;
        if self.me.saved {
            self.close_view();
        }
        self.show(Screen::Session)
    }

    /// Каже вікну на екрані, а якщо його саме замінюють — свіжому, щойно те озветься.
    pub(super) fn tell_soon(&mut self, news: GuardNews) -> Result<(), Fatal> {
        if self.ui.as_ref().is_some_and(|ui| ui.greeted) {
            return self.tell(&ToUi::Guard(news));
        }
        self.safety.outcome.get_or_insert(news);
        Ok(())
    }

    /// Чим скінчилось те, заради чого вікно замінили.
    pub(super) fn greet_outcome(&mut self) -> Result<(), Fatal> {
        let outcome = self.safety.outcome.take();
        outcome.map_or(Ok(()), |news| self.tell_all(&ToUi::Guard(news)))
    }

    /// Екрану — що вже відомо про акаунт на ньому.
    pub(super) fn greet_known(&mut self) -> Result<(), Fatal> {
        if let Some(devices) = &self.me.known.devices {
            let news = GuardNews::Devices(devices.clone());
            self.tell(&ToUi::Guard(news))?;
        }
        self.tell_two_factor()
    }
}
