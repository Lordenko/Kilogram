//! Акаунти відкритого профілю очима головного потоку: хто на екрані, хто працює без нього, як вони
//! міняються (`ARCHITECTURE.md` §1.14, §12.3).
//!
//! UI бачить один акаунт і про решту знає лише рядок у списку. Тож усе, що ядро робить для акаунта,
//! іде через [`Daemon::at`]: він підставляє потрібний на місце [`Daemon::me`], а [`Daemon::tell`]
//! мовчить, доки той не на екрані. Забути про це в новому повідомленні не можна.

use std::time::Instant;

use kg_ipc::{
    ACCOUNTS_MAX, AccountEvent, AccountRow, Accounts, Entering, GuardNews, Link, LoginRefusal,
    ToUi, WarmNews,
};
use kg_store::chats::Room;

use super::guard::Known;
use super::places::Places;
use super::{Daemon, Desk, Screen, Stage};
use crate::account;
use crate::chats::Ask;
use crate::files::Files;
use crate::keeper::{Resident, Saved, Task};
use crate::net::{Act, Line, Work};
use crate::outside::Errand;
use crate::process::Fatal;
use crate::seat::Seat;

/// Акаунт або вхід у нього. Після блокування не лишається.
pub(super) struct Tenant {
    pub(super) seat: Seat,
    /// Номер для UI: лише з ним той може попросити цей акаунт.
    slot: u8,
    /// Той, який відкриє пароль-примус.
    reserve: bool,
    /// Чи є він у профілі; ні — це ще вхід.
    pub(super) saved: bool,
    premium: bool,
    unread: u32,
    pub(super) link: Link,
    pub(super) stage: Stage,
    /// Скільки введених кроків входу ще без відповіді.
    pub(super) typed: u8,
    pub(super) desk: Desk,
    /// Файли в дорозі.
    pub(super) files: Files,
    /// Пристрої й хмарний пароль.
    pub(super) known: Known,
}

impl Tenant {
    /// Чи має акаунт Premium: чужих власних емодзі сервер без нього не бере.
    pub(super) const fn is_premium(&self) -> bool {
        self.premium
    }

    /// Нічий: профіль закрито або акаунта саме міняють.
    pub(super) fn nobody() -> Self {
        Self::new(Seat::NOBODY, 0, false)
    }

    fn new(seat: Seat, slot: u8, reserve: bool) -> Self {
        Self {
            seat,
            slot,
            reserve,
            saved: false,
            premium: false,
            unread: 0,
            link: Link::Off,
            stage: Stage::Unknown,
            typed: 0,
            desk: Desk::default(),
            files: Files::default(),
            known: Known::default(),
        }
    }

    const fn name(&self) -> &str {
        match &self.stage {
            Stage::Account(name) => name.as_str(),
            Stage::Unknown | Stage::Login(_) => "",
        }
    }
}

impl Daemon {
    fn tenants(&self) -> impl Iterator<Item = &Tenant> {
        let me = Some(&self.me).filter(|me| me.seat != Seat::NOBODY);
        me.into_iter().chain(&self.others)
    }

    /// Записані акаунти самого профілю, без резервного.
    fn own(&self) -> impl Iterator<Item = &Tenant> {
        self.tenants()
            .filter(|tenant| tenant.saved && !tenant.reserve)
    }

    pub(super) fn has_account(&self) -> bool {
        self.own().next().is_some()
    }

    /// Місця всіх акаунтів: першим — того, що на екрані.
    pub(super) fn seats(&self) -> Vec<Seat> {
        self.tenants().map(|tenant| tenant.seat).collect()
    }

    /// Коли прокинутись заради файлів.
    pub(super) fn files_deadline(&self) -> Option<Instant> {
        let busy = self.tenants().filter(|tenant| tenant.desk.epoch.is_some());
        busy.filter_map(|tenant| tenant.files.deadline()).min()
    }

    /// Підставляє акаунт на місце `me`. `false` — його вже немає.
    fn serve(&mut self, seat: Seat) -> bool {
        if self.me.seat == seat {
            return true;
        }
        let place = self.others.iter().position(|tenant| tenant.seat == seat);
        let Some(place) = place else {
            return false;
        };
        let found = self.others.swap_remove(place);
        let old = std::mem::replace(&mut self.me, found);
        if old.seat != Seat::NOBODY {
            self.others.push(old);
        }
        true
    }

    /// Робить `what` для акаунта на місці `seat`; його вже немає — нічого.
    pub(super) fn at(
        &mut self,
        seat: Seat,
        what: impl FnOnce(&mut Self) -> Result<(), Fatal>,
    ) -> Result<(), Fatal> {
        if !self.serve(seat) {
            return Ok(());
        }
        let done = what(self);
        self.serve(self.shown);
        done
    }

    /// Профіль відкрито: мережа отримує його акаунти. Якщо його вже й блокують, вони не потрібні:
    /// ключі зникають разом із ними.
    pub(super) fn open_accounts(
        &mut self,
        residents: Vec<Resident>,
        active: Option<Seat>,
    ) -> Result<(), Fatal> {
        if self.in_force.is_none() {
            return Ok(());
        }
        self.held.clear();
        self.slits.clear();
        self.talk.uncover();
        self.line(Line::Direct(self.direct));
        let (mut accounts, mut rest) = (Vec::new(), Vec::new());
        for resident in residents {
            let Resident {
                seat,
                reserve,
                mut account,
                unread,
                places,
                follow,
            } = resident;
            let mut tenant = Tenant::new(seat, self.free_slot(), reserve);
            tenant.saved = true;
            tenant.premium = account.premium;
            tenant.unread = unread;
            tenant.desk.places = Places::new(places);
            tenant.stage = Stage::Account(account.name.clone());
            self.others.push(tenant);
            rest.push((seat, std::mem::take(&mut account.lines), follow));
            accounts.push((seat, reserve, account));
        }
        self.net.open(accounts, self.system.now.route());
        for (seat, lines, follow) in rest {
            self.net.carry(seat, lines);
            self.at(seat, |daemon| {
                daemon.follow(follow);
                Ok(())
            })?;
        }
        self.active = (active, active);
        let first = self.own().map(|tenant| tenant.seat).min();
        match active.or(first) {
            Some(seat) => {
                self.at(seat, |daemon| {
                    daemon.me.desk.places.plan_resume();
                    Ok(())
                })?;
                self.turn_to(seat)
            }
            None => self.enter(false, None),
        }
    }

    /// Вікно вперше показало профіль: далі — розмова, яка була на екрані до блокування. Натиснуте
    /// сповіщення сильніше: чат, про який не питали, став би прочитаним.
    pub(super) fn resume(&mut self) -> Result<(), Fatal> {
        let room = self.me.desk.places.take_resume();
        match room.filter(|_| self.me.desk.epoch.is_some() && !self.is_noted(self.shown)) {
            Some(Room { chat, topic }) => self.tell(&ToUi::Warm(WarmNews::Resume { chat, topic })),
            None => Ok(()),
        }
    }

    /// Де людина спинилась у чатах — перед закриттям бази. Що дивились у резервному акаунті, не
    /// пишемо, як і те, що він був на екрані.
    pub(super) fn take_places(&mut self) -> Vec<(Seat, kg_store::chats::Places)> {
        let all = std::iter::once(&mut self.me).chain(&mut self.others);
        let own = all.filter(|tenant| tenant.saved && !tenant.reserve);
        let left = own.filter_map(|tenant| {
            let Desk { places, room, .. } = &mut tenant.desk;
            Some((tenant.seat, places.leave(*room)?))
        });
        left.collect()
    }

    /// Паніка: місць не записувати.
    pub(super) fn drop_places(&mut self) {
        self.me.desk.places.mute();
        for tenant in &mut self.others {
            tenant.desk.places.mute();
        }
    }

    /// З кого починати наступного разу, якщо це вже не той, з кого почали цього.
    pub(super) fn take_active(&mut self) -> Option<Task> {
        let (now, stored) = std::mem::take(&mut self.active);
        now.filter(|_| now != stored).map(Task::Active)
    }

    /// Профіль закривають: ні чатів, ні файлів, ні входу. Мережа забуває своє сама.
    pub(super) fn forget_accounts(&mut self) {
        self.player.hush();
        self.hush_keys();
        self.killed.extend(self.player.take_killed());
        for seat in self.seats() {
            self.outside.send((seat, 0), Errand::Close);
            self.outside.send((seat, 0), Errand::Abandon);
        }
        // Мережу спиняють раніше, ніж закривають базу, і чатів тоді вже не буде.
        let left = self.take_places();
        self.left_places.extend(left);
        self.close_dialog();
        self.close_opener();
        self.design_pick = None;
        self.blur_by = None;
        self.others.clear();
        self.me = Tenant::nobody();
        (self.shown, self.before) = (Seat::NOBODY, Seat::NOBODY);
        self.stale = false;
    }

    /// Номер, якого зараз не має ніхто. Рахунок — з кожного розблокування спочатку: з довшого
    /// зламаний UI дізнався б, що відкривали ще якийсь профіль.
    fn free_slot(&self) -> u8 {
        let last = self.tenants().map(|tenant| tenant.slot).max().unwrap_or(0);
        let free = |slot: &u8| self.tenants().all(|tenant| tenant.slot != *slot);
        last.checked_add(1)
            .or_else(|| (1..=u8::MAX).find(free))
            .unwrap_or(0)
    }

    /// Вхід на екран. `why` — чому доводиться входити.
    pub(super) fn enter(&mut self, reserve: bool, why: Option<LoginRefusal>) -> Result<(), Fatal> {
        let seat = self.seats.next();
        self.others
            .push(Tenant::new(seat, self.free_slot(), reserve));
        self.net.log_in(seat, reserve, why);
        self.turn_to(seat)
    }

    /// Показує інший акаунт. Викликати лише поза [`Self::at`] або останнім у ньому. У сховище про
    /// це не пише: перемикань може бути скільки завгодно, а закриття бази чекало б за всіма
    /// (`AUDIT.md` S166).
    pub(super) fn turn_to(&mut self, seat: Seat) -> Result<(), Fatal> {
        if seat != self.shown {
            if self.serve(self.shown) {
                if self.me.saved {
                    self.before = self.shown;
                }
                self.hide()?;
            }
            self.shown = seat;
            self.serve(seat);
            if self.is_watched() {
                self.noticed();
            }
        }
        self.note_active();
        // Пароль від хмари лишився в цьому вікні: далі — свіже (`AUDIT.md` S164). Екран входу
        // лишається: на ньому — чому доводиться входити знову.
        if self.me.saved && std::mem::take(&mut self.typed_secret) {
            return self.renew_ui(None);
        }
        if self.ui.as_ref().is_some_and(|ui| ui.greeted) {
            self.arriving = self.arriving.saturating_add(1);
        }
        self.tell(&ToUi::Guard(GuardNews::Switched))?;
        self.greet_account()
    }

    /// Свій акаунт на екрані: з нього й починати наступного разу.
    fn note_active(&mut self) {
        if self.me.saved && !self.me.reserve {
            self.active.0 = Some(self.me.seat);
        }
    }

    /// Те, що було на екрані, туди більше не йде. Вхід, якого не скінчили, кидаємо.
    fn hide(&mut self) -> Result<(), Fatal> {
        self.end_dialog();
        self.close_opener();
        if !self.me.saved {
            self.leave();
        } else {
            self.close_view();
        }
        self.miss_design()
    }

    /// Вікна, яке показувало цей акаунт, більше немає.
    pub(super) fn close_view(&mut self) {
        self.absent();
        let desk = &mut self.me.desk;
        (desk.window, desk.stale, desk.typing) = (None, false, None);
        desk.room = None;
        // Поза межею `ask`: прохань там уже може бути повно, а вікно чату мусить закритись.
        let view = |old: &Ask| matches!(old, Ask::Open { .. } | Ask::Close | Ask::Page { .. });
        desk.asks.retain(|old| !view(old));
        desk.asks.push_back(Ask::Close);
        self.me.files.leave();
        self.player.leave();
        self.killed.extend(self.player.take_killed());
    }

    /// Акаунта більше немає ні тут, ні в мережі.
    fn leave(&mut self) {
        let seat = std::mem::replace(&mut self.me, Tenant::nobody()).seat;
        if seat == self.shown {
            self.player.leave();
        }
        self.player.forget(seat);
        self.killed.extend(self.player.take_killed());
        self.outside.send((seat, 0), Errand::Close);
        self.outside.send((seat, 0), Errand::Abandon);
        self.net.leave(seat);
        self.unring(seat);
        self.stale = true;
    }

    /// Серверу: людини в цьому акаунті вже немає.
    pub(super) fn absent(&mut self) {
        let desk = &mut self.me.desk;
        if let (Some(epoch), Some(_)) = (desk.epoch, desk.present.take()) {
            let _ = self.net.work(self.me.seat, epoch, Work::Presence(false));
        }
    }

    /// UI просить інший акаунт. Відповідь — завжди: до неї він не показує нічого про чати.
    pub(super) fn switch(&mut self, slot: u8) -> Result<(), Fatal> {
        if !self.may_turn() {
            return self.turn_to(self.shown);
        }
        let there = self.tenants().find(|tenant| tenant.slot == slot);
        let seat = there.map_or(self.shown, |tenant| tenant.seat);
        self.turn_to(seat)
    }

    /// Кожна зміна — це нове вікно чатів, а новий вхід — ще й з'єднання з Telegram: зламаний UI
    /// не мусить засипати цим ні чергу, ні сервер. Людина так швидко не натискає.
    fn may_turn(&mut self) -> bool {
        self.turns.allows(Instant::now())
    }

    pub(super) fn add_account(&mut self) -> Result<(), Fatal> {
        // Друге натискання: вхід уже на екрані.
        if !self.me.saved {
            return Ok(());
        }
        if self.is_full() {
            return self.notice(AccountEvent::Full, String::new());
        }
        if !self.may_turn() {
            return self.turn_to(self.shown);
        }
        self.enter(false, None)
    }

    fn is_full(&self) -> bool {
        let premiums = self.own().filter(|tenant| tenant.premium).count();
        self.own().count() >= account::limit(premiums)
    }

    /// Чи ввійшли вже в резервний акаунт.
    pub(super) fn has_reserve(&self) -> bool {
        self.tenants().any(|tenant| tenant.reserve && tenant.saved)
    }

    fn notice(&mut self, what: AccountEvent, name: String) -> Result<(), Fatal> {
        self.tell_soon(GuardNews::Notice { what, name })
    }

    /// Мережа впустила нас: записати.
    pub(super) fn logged_in(&mut self, account: crate::net::Account) -> Result<(), Fatal> {
        self.me.typed = 0;
        self.me.stage = Stage::Unknown;
        self.me.premium = account.premium;
        self.keeper.send(Task::SaveAccount {
            seat: self.me.seat,
            reserve: self.me.reserve,
            account,
        })
    }

    pub(super) fn account_saved(&mut self, saved: Saved) -> Result<(), Fatal> {
        let seat = self.me.seat;
        self.net
            .at(seat, Act::Saved(matches!(saved, Saved::Done(..))));
        match saved {
            Saved::Done(name, follow) => {
                self.me.saved = true;
                self.me.stage = Stage::Account(name.clone());
                self.net.carry(seat, Vec::new());
                self.follow(*follow);
                self.note_active();
                self.stale = true;
                if self.me.seat == self.shown && std::mem::take(&mut self.typed_secret) {
                    return self.renew_ui(None);
                }
                self.tell(&ToUi::Account(name))?;
                self.tell_reserve()
            }
            // Вийде мережа сама, скільки б це не тривало, і скаже: тоді й звільниться місце.
            Saved::Same => {
                self.me = Tenant::nobody();
                self.fall_back(None)?;
                self.notice(AccountEvent::Same, String::new())
            }
            // Далі — `signed_out`: незаписаний вхід мережа скасує.
            Saved::Failed => Ok(()),
        }
    }

    /// Після акаунта, якого вже немає: той, що був на екрані до нього, перший свій або вхід.
    fn fall_back(&mut self, why: Option<LoginRefusal>) -> Result<(), Fatal> {
        let before = self.tenants().map(|tenant| tenant.seat);
        let before = before.filter(|seat| *seat == self.before).min();
        match before.or_else(|| self.own().map(|tenant| tenant.seat).min()) {
            Some(seat) => self.turn_to(seat),
            None => self.enter(false, why),
        }
    }

    /// Сесії на сервері більше немає.
    pub(super) fn signed_out(&mut self, why: Option<LoginRefusal>) -> Result<(), Fatal> {
        let shown = self.me.seat == self.shown;
        let (saved, reserve) = (self.me.saved, self.me.reserve);
        let name = self.me.name().to_owned();
        if saved {
            self.keeper.send(Task::RemoveAccount(self.me.seat))?;
        }
        if shown {
            self.end_dialog();
            // Браузер відповів би вже наступному акаунту.
            self.close_opener();
            self.miss_design()?;
        }
        self.leave();
        // Вхід, якого не вийшло записати: ще раз, із поясненням.
        if !saved {
            return self.enter(reserve, why);
        }
        if shown {
            self.fall_back(why)?;
        } else {
            self.serve(self.shown);
        }
        if reserve {
            self.tell_reserve()?;
        }
        // На екрані входу про це вже сказано.
        if why.is_some() && self.me.saved {
            return self.notice(AccountEvent::Lost, name);
        }
        Ok(())
    }

    /// Сервер сказав, як акаунт зветься зараз.
    pub(super) fn renamed(&mut self, name: String, premium: bool) -> Result<(), Fatal> {
        if !self.me.saved || (self.me.name() == name && self.me.premium == premium) {
            return Ok(());
        }
        self.me.premium = premium;
        self.me.stage = Stage::Account(name.clone());
        self.stale = true;
        self.keeper.send(Task::Rename {
            seat: self.me.seat,
            name,
            premium,
        })?;
        self.tell_reserve()
    }

    pub(super) fn counted(&mut self, unread: u32) {
        self.stale |= self.me.unread != unread;
        self.me.unread = unread;
    }

    /// Чий резервний акаунт — екрану безпеки.
    pub(super) fn tell_reserve(&mut self) -> Result<(), Fatal> {
        let reserve = self.tenants().find(|tenant| tenant.reserve && tenant.saved);
        let name = reserve.map(|tenant| tenant.name().to_owned());
        self.tell_all(&ToUi::Guard(GuardNews::Reserve(name)))
    }

    /// Список акаунтів — коли він змінився, а попереднє UI вже прочитав.
    pub(super) fn serve_list(&mut self) -> Result<(), Fatal> {
        let reads = self.ui.as_ref().is_some_and(|ui| !ui.has_queued());
        if self.stale && reads && self.screen == Screen::Session {
            return self.tell_list();
        }
        Ok(())
    }

    fn tell_list(&mut self) -> Result<(), Fatal> {
        self.stale = false;
        let mut saved: Vec<_> = self.tenants().filter(|tenant| tenant.saved).collect();
        saved.sort_by_key(|tenant| (tenant.reserve, tenant.seat));
        let row = |tenant: &Tenant| AccountRow {
            slot: tenant.slot,
            unread: tenant.unread,
            alert: tenant.known.alarms(),
            name: tenant.name().to_owned(),
        };
        let shown = self.tenants().find(|tenant| tenant.seat == self.shown);
        let entering = match shown {
            Some(tenant) if !tenant.saved && tenant.reserve => Entering::Reserve,
            Some(tenant) if !tenant.saved => Entering::Own,
            _ => Entering::Nobody,
        };
        let accounts = Accounts {
            shown: shown.map_or(0, |tenant| tenant.slot),
            entering,
            full: self.is_full(),
            rows: saved.into_iter().take(ACCOUNTS_MAX).map(row).collect(),
        };
        self.tell_all(&ToUi::Guard(GuardNews::Accounts(accounts)))
    }

    /// Екрану — все, що відомо про акаунт на ньому.
    pub(super) fn greet_account(&mut self) -> Result<(), Fatal> {
        self.tell_list()?;
        self.tell(&ToUi::Link(self.me.link))?;
        match &self.me.stage {
            Stage::Unknown => {}
            Stage::Login(step) => self.tell(&ToUi::Login(step.clone()))?,
            Stage::Account(name) => self.tell(&ToUi::Account(name.clone()))?,
        }
        self.present();
        self.tell_reserve()?;
        self.greet_known()?;
        let notices = std::mem::take(&mut self.me.desk.notices);
        notices.iter().try_for_each(|notice| self.tell(notice))
    }
}
