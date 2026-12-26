//! Проксі, сповіщення й автозавантаження очима головного потоку: що людина вибрала і що вже записано.

use std::sync::Arc;

use grammers_mtproto::transport::ProxyLink;
use kg_ipc::{
    Link, LoadRules, Notify, Privacy, PrivacyRefusal, ProxyRefusal, StudioNews, SystemAsk,
    SystemNews, ToUi,
};

use super::{Daemon, Screen, Stage};
use crate::keeper::Task;
use crate::net::{Act, Order, PrivacyAsk, Route};
use crate::process::Fatal;
use crate::system::{Saved, Setting, Settings};

pub(super) struct System {
    /// Записане: лише поки профіль відкрито.
    pub(super) now: Settings,
    /// Чого сховище ще не взяло: по одному на кожне налаштування, інакше зламаний UI засипав би
    /// чергу (`AUDIT.md` S45).
    proxy: Option<Setting>,
    notify: Option<Setting>,
    autoload: Option<Setting>,
    loads: Option<Setting>,
    /// Що сховище пише зараз.
    saving: Option<Setting>,
}

impl System {
    pub(super) const fn new() -> Self {
        Self {
            now: Settings::NONE,
            proxy: None,
            notify: None,
            autoload: None,
            loads: None,
            saving: None,
        }
    }

    /// Наступне завдання сховищу.
    pub(super) fn next(&mut self) -> Option<Task> {
        let next = self.proxy.take().or_else(|| self.notify.take());
        let next = next.or_else(|| self.autoload.take());
        let next = next.or_else(|| self.loads.take());
        self.saving.clone_from(&next);
        next.map(Task::System)
    }

    /// Які сповіщення людина хоче, навіть якщо цього ще не записано.
    pub(super) const fn notify_wanted(&self) -> Notify {
        match (&self.notify, &self.saving) {
            (Some(Setting::Notify(mode)), _) | (_, Some(Setting::Notify(mode))) => *mode,
            _ => self.now.notify,
        }
    }

    /// Що забирати без натиску, навіть якщо цього ще не записано. `None` — нічого й ніде: правила
    /// діють лише з увімкненим вимикачем (F450).
    pub(super) const fn loads_wanted(&self) -> Option<LoadRules> {
        let on = match (&self.autoload, &self.saving) {
            (Some(Setting::Autoload(on)), _) | (_, Some(Setting::Autoload(on))) => *on,
            _ => self.now.autoload,
        };
        let rules = match (&self.loads, &self.saving) {
            (Some(Setting::Loads(rules)), _) | (_, Some(Setting::Loads(rules))) => *rules,
            _ => self.now.loads,
        };
        if on { Some(rules) } else { None }
    }

    /// Дорога, яку людина вибрала, а сховище ще не записало. Заблоковане ядро лишається на зв'язку
    /// до двох діб, тож мусить піти саме нею (`AUDIT.md` S172).
    pub(super) fn route_wanted(&self) -> Option<Route> {
        let wanted = self.proxy.as_ref().or(self.saving.as_ref())?;
        let Setting::Proxy(proxy) = wanted else {
            return None;
        };
        let settings = Settings {
            proxy: proxy.clone(),
            unsure: false,
            ..Settings::NONE
        };
        Some(settings.route())
    }

    /// Профіль закривають: обране дописати, решту забути.
    pub(super) fn close(&mut self) -> Vec<Task> {
        self.now = Settings::NONE;
        let last = std::iter::from_fn(|| self.next()).collect();
        self.saving = None;
        last
    }
}

impl Daemon {
    pub(super) fn system(&mut self, ask: SystemAsk<'_>) -> Result<(), Fatal> {
        if let SystemAsk::FreeChip { places } = ask {
            // Поза екраном створення сховище є, а разом із чужими місцями зникло б і його.
            return if self.screen == Screen::Setup && self.busy.is_none() {
                self.look_at_chip(Task::FreeChip(places))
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
            SystemAsk::Autoload(on) => self.system.autoload = Some(Setting::Autoload(on)),
            SystemAsk::FreeChip { .. } => return Ok(()),
            SystemAsk::Privacy => return self.ask_privacy(PrivacyAsk::Show),
            SystemAsk::LastSeen(seen) => return self.ask_privacy(PrivacyAsk::LastSeen(seen)),
            SystemAsk::HideRead(hide) => return self.ask_privacy(PrivacyAsk::HideRead(hide)),
        }
        self.save_wanted()
    }

    /// Що забирати без натиску: пишеться так само, як вимикач.
    pub(super) fn set_loads(&mut self, rules: LoadRules) -> Result<(), Fatal> {
        if self.screen != Screen::Session || self.in_force.is_none() {
            return Ok(());
        }
        self.system.loads = Some(Setting::Loads(rules));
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
        self.system.saving = None;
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
            Setting::Autoload(on) => {
                if done {
                    self.system.now.autoload = on;
                }
                self.tell_autoload()
            }
            Setting::Loads(rules) => {
                if done {
                    self.system.now.loads = rules;
                }
                self.tell_loads()
            }
        }
    }

    pub(super) fn greet_system(&mut self) -> Result<(), Fatal> {
        self.tell_proxy(None)?;
        self.tell_autoload()?;
        self.tell_loads()?;
        self.tell_notify()
    }

    fn tell_autoload(&mut self) -> Result<(), Fatal> {
        let on = self.system.now.autoload;
        self.tell(&ToUi::System(SystemNews::Autoload(on)))
    }

    fn tell_loads(&mut self) -> Result<(), Fatal> {
        let rules = self.system.now.loads;
        self.tell(&ToUi::Studio(StudioNews::Loads(rules)))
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
