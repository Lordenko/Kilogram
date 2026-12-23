//! Проксі й сповіщення очима головного потоку: що людина вибрала і що вже записано.

use std::sync::Arc;

use grammers_mtproto::transport::ProxyLink;
use kg_ipc::{Link, Notify, Privacy, PrivacyRefusal, ProxyRefusal, SystemAsk, SystemNews, ToUi};

use super::{Daemon, Screen, Stage};
use crate::keeper::Task;
use crate::net::{Act, Order, PrivacyAsk};
use crate::process::Fatal;
use crate::system::{Saved, Setting, Settings};

pub(super) struct System {
    /// Записане: лише поки профіль відкрито.
    pub(super) now: Settings,
    /// Чого сховище ще не взяло: по одному на кожне налаштування, інакше зламаний UI засипав би
    /// чергу (`AUDIT.md` S45).
    proxy: Option<Setting>,
    notify: Option<Setting>,
}

impl System {
    pub(super) const fn new() -> Self {
        Self {
            now: Settings::NONE,
            proxy: None,
            notify: None,
        }
    }

    /// Наступне завдання сховищу.
    pub(super) fn next(&mut self) -> Option<Task> {
        let next = self.proxy.take().or_else(|| self.notify.take());
        next.map(Task::System)
    }

    /// Які сповіщення людина хоче, навіть якщо цього ще не записано.
    pub(super) const fn notify_wanted(&self) -> Notify {
        match self.notify {
            Some(Setting::Notify(mode)) => mode,
            _ => self.now.notify,
        }
    }

    /// Профіль закривають: обране дописати, решту забути.
    pub(super) fn close(&mut self) -> Vec<Task> {
        self.now = Settings::NONE;
        std::iter::from_fn(|| self.next()).collect()
    }
}

impl Daemon {
    pub(super) fn system(&mut self, ask: SystemAsk<'_>) -> Result<(), Fatal> {
        if ask == SystemAsk::FreeChip {
            // Поза екраном створення сховище є, а разом із чужими місцями зникло б і його.
            return if self.screen == Screen::Setup && self.busy.is_none() {
                self.look_at_chip(Task::FreeChip)
            } else {
                Ok(())
            };
        }
        // Запізніле: профіль уже закривають.
        if self.screen != Screen::Session || self.in_force.is_none() {
            return Ok(());
        }
        match ask {
            SystemAsk::SetProxy(link) => {
                let Some(link) = ProxyLink::parse(link) else {
                    return self.tell_proxy(Some(ProxyRefusal::Link));
                };
                let link = Arc::new(link);
                self.system.proxy = Some(Setting::Proxy(Some(Saved { link, on: true })));
            }
            SystemAsk::UseProxy(on) => {
                // Останнє, чого хотіли, навіть якщо воно ще не на диску.
                let last = match self.system.proxy.take() {
                    Some(Setting::Proxy(last)) => last,
                    _ => self.system.now.proxy.clone(),
                };
                let Some(Saved { link, .. }) = last else {
                    return self.tell_proxy(None);
                };
                self.system.proxy = Some(Setting::Proxy(Some(Saved { link, on })));
            }
            SystemAsk::ForgetProxy => self.system.proxy = Some(Setting::Proxy(None)),
            SystemAsk::Notify(mode) => self.system.notify = Some(Setting::Notify(mode)),
            SystemAsk::FreeChip => return Ok(()),
            SystemAsk::Privacy => return self.ask_privacy(PrivacyAsk::Show),
            SystemAsk::LastSeen(seen) => return self.ask_privacy(PrivacyAsk::LastSeen(seen)),
            SystemAsk::HideRead(hide) => return self.ask_privacy(PrivacyAsk::HideRead(hide)),
        }
        self.save_wanted()
    }

    /// По одному проханню: зламаний UI засипав би сервер від імені людини. На те, що прийшло
    /// зарано, відповість попереднє.
    fn ask_privacy(&mut self, ask: PrivacyAsk) -> Result<(), Fatal> {
        if !matches!(self.me.stage, Stage::Account(_)) || self.me.desk.epoch.is_none() {
            return Ok(());
        }
        if self.me.link != Link::Online {
            return self.privacy(None, Some(PrivacyRefusal::Offline));
        }
        if !std::mem::replace(&mut self.me.known.settling, true) {
            self.net.at(self.me.seat, Act::Privacy(ask));
        }
        Ok(())
    }

    pub(super) fn privacy(
        &mut self,
        now: Option<Privacy>,
        refused: Option<PrivacyRefusal>,
    ) -> Result<(), Fatal> {
        self.me.known.settling = false;
        self.tell(&ToUi::System(SystemNews::Privacy { now, refused }))
    }

    /// Питання до чипа — по одному: зламаний UI засипав би ними чергу сховища.
    pub(super) fn look_at_chip(&mut self, task: Task) -> Result<(), Fatal> {
        if self.asked {
            return Ok(());
        }
        self.asked = true;
        self.keeper.send(task)
    }

    /// Що вийшло із записом; `None` — нічого.
    pub(super) fn system_saved(&mut self, setting: Setting, done: bool) -> Result<(), Fatal> {
        self.asked = false;
        self.save_wanted()?;
        if self.in_force.is_none() {
            return Ok(());
        }
        match setting {
            Setting::Proxy(saved) => {
                if done {
                    self.system.now.proxy = saved;
                    self.system.now.unsure = false;
                    self.net.order(Order::Route(self.system.now.route()));
                }
                self.tell_proxy((!done).then_some(ProxyRefusal::Failed))
            }
            Setting::Notify(mode) => {
                if done && self.system.now.notify != mode {
                    self.system.now.notify = mode;
                    // Показане мало інший вигляд; може, саме його й не хочуть бачити.
                    self.notes.clear();
                }
                self.tell_notify()
            }
        }
    }

    pub(super) fn greet_system(&mut self) -> Result<(), Fatal> {
        self.tell_proxy(None)?;
        self.tell_notify()
    }

    fn tell_proxy(&mut self, refused: Option<ProxyRefusal>) -> Result<(), Fatal> {
        let saved = self.system.now.proxy.as_ref().map(Saved::shown);
        self.tell(&ToUi::System(SystemNews::Proxy { saved, refused }))
    }

    fn tell_notify(&mut self) -> Result<(), Fatal> {
        let mode = self.system.now.notify;
        self.tell(&ToUi::System(SystemNews::Notify(mode)))
    }
}
