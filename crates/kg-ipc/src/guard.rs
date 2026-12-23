//! Екран безпеки — паролі, інші профілі, пристрої акаунта — і список акаунтів.
//!
//! UI бачить один акаунт. Номера акаунта немає в жодному іншому повідомленні: усе, що UI сказав до
//! [`GuardAsk::Switch`], — про попередній, а все, що ядро сказало після [`GuardNews::Switched`], —
//! про новий (`ARCHITECTURE.md` §12.3).
//!
//! Чи є паролі-примуси, резервний чи прихований профіль, ядро саме не каже: лише у відповідь на дію
//! з поточним паролем (інваріант 6, `ARCHITECTURE.md` §1.14).

use crate::schema::{PASSWORD_MAX, SHOWN_TEXT_MAX};
use crate::wire::{Reader, WireError, by_code, code, put_text};

/// Найбільше тіло з двома паролями: прапорці, довжина першого, обидва.
pub(crate) const TWO_PASSWORDS_MAX: usize = 2 + 2 + 2 * PASSWORD_MAX;
/// Скільки пристроїв показуємо.
pub const DEVICES_MAX: usize = 100;
/// Рядок про пристрій. Довші обрізає ядро.
pub const DEVICE_TEXT_MAX: usize = 128;
/// Скільки рядків у списку акаунтів: шість своїх і резервний.
pub const ACCOUNTS_MAX: usize = 7;

const CHANGE_PASSWORD: u16 = 0x70;
const ADD_DURESS: u16 = 0x71;
const REMOVE_DURESS: u16 = 0x72;
const CREATE_HIDDEN: u16 = 0x73;
const RESERVE: u16 = 0x74;
const SWITCH: u16 = 0x75;
const ERASE_AFTER: u16 = 0x76;
const END_DEVICE: u16 = 0x78;
const CONFIRM_DEVICE: u16 = 0x7a;
/// Прохання без подробиць: яке саме — один байт.
const PLAIN: u16 = 0x7b;

const DONE: u16 = 0x170;
const REFUSED: u16 = 0x171;
const RESERVE_NAME: u16 = 0x172;
const ERASES_AFTER: u16 = 0x173;
const DEVICE_LIST: u16 = 0x174;
const DEVICE_REFUSED: u16 = 0x175;
const TWO_FACTOR: u16 = 0x176;
const ACCOUNTS: u16 = 0x177;
const SWITCHED: u16 = 0x178;
const ACCOUNT_NOTICE: u16 = 0x179;

/// Чого UI хоче від безпеки. Паролі — поточний і, де треба, новий.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GuardAsk<'a> {
    /// Змінити пароль профілю.
    ChangePassword {
        /// Поточний.
        current: &'a str,
        /// Новий.
        new: &'a str,
    },
    /// Додати пароль-примус.
    AddDuress {
        /// Вийти з акаунта на сервері.
        log_out: bool,
        /// Завершити на сервері решту сесій.
        end_others: bool,
        /// Поточний.
        current: &'a str,
        /// Пароль-примус.
        new: &'a str,
    },
    /// Прибрати всі паролі-примуси.
    RemoveDuress {
        /// Поточний.
        current: &'a str,
    },
    /// Створити прихований профіль.
    CreateHidden {
        /// Поточний.
        current: &'a str,
        /// Пароль нового профілю.
        new: &'a str,
    },
    /// Увійти в резервний акаунт; профілю для нього ще немає — створити. Після
    /// [`GuardDone::ReserveReady`] — [`GuardNews::Switched`] і вхід.
    Reserve {
        /// Поточний.
        current: &'a str,
    },
    /// Показати інший акаунт: номер — із [`GuardNews::Accounts`]. Вхід, який на екрані, при цьому
    /// кидають. Відповідь — завжди [`GuardNews::Switched`], хоч би такого акаунта вже й не було.
    Switch(u8),
    /// Увійти ще в один акаунт. Відповідь — [`GuardNews::Switched`] чи [`GuardNews::Notice`].
    AddAccount,
    /// Відповідь на кожне [`GuardNews::Switched`]: попередній акаунт забуто, і все далі — про
    /// новий. Доти прохання про акаунт ядро не бере: UI міг послати їх, ще не знаючи, що на екрані
    /// вже інший.
    Arrived,
    /// Після скількох невдалих спроб стирати все; 0 — не стирати.
    EraseAfter {
        /// Скількох.
        times: u8,
        /// Поточний — щоб послабити межу; тоді відповідь — як на решту дій із паролем. Порожній —
        /// щоб посилити; відповідь — [`GuardNews::ErasesAfter`].
        current: &'a str,
    },
    /// Показати пристрої акаунта. Відповідь — [`GuardNews::Devices`].
    Devices,
    /// Завершити сесію пристрою.
    EndDevice(i64),
    /// Завершити всі сесії, крім цієї.
    EndOthers,
    /// Новий вхід — це я.
    ConfirmDevice(i64),
    /// Про хмарний пароль нагадати пізніше.
    RemindLater,
    /// Форму, у якій набирали пароль, закрито. Відповідь — свіжий процес UI і
    /// [`GuardRefusal::Closed`] у ньому: рядків у купі Dart не стерти (`AUDIT.md` S164).
    Left,
}

const PLAINS: [GuardAsk<'static>; 6] = [
    GuardAsk::Devices,
    GuardAsk::EndOthers,
    GuardAsk::RemindLater,
    GuardAsk::AddAccount,
    GuardAsk::Arrived,
    GuardAsk::Left,
];

/// Що зроблено.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardDone {
    /// Пароль змінено.
    PasswordChanged,
    /// Пароль-примус додано.
    DuressAdded,
    /// Паролі-примуси прибрано.
    DuressRemoved,
    /// Прихований профіль створено.
    HiddenCreated,
    /// Резервний профіль є: далі — вхід у його акаунт.
    ReserveReady,
    /// Межу невдалих спроб послаблено.
    LimitChanged,
}

const DEEDS: [GuardDone; 6] = [
    GuardDone::PasswordChanged,
    GuardDone::DuressAdded,
    GuardDone::DuressRemoved,
    GuardDone::HiddenCreated,
    GuardDone::ReserveReady,
    GuardDone::LimitChanged,
];

/// Чому дії з паролем не зроблено. Нічого не змінилось.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardRefusal {
    /// Поточний пароль не той.
    WrongPassword,
    /// Наступна спроба — пізніше.
    TooEarly,
    /// Новий пароль закороткий.
    TooShort,
    /// Пароль задовгий.
    TooLong,
    /// Символ, якого не ввести на іншій клавіатурі.
    Forbidden,
    /// Новий пароль уже відкриває цей профіль чи той, про який він знає.
    InUse,
    /// Місць більше немає або цей профіль так не вміє. Що саме — не кажемо.
    Unavailable,
    /// Спершу прибрати паролі-примуси: про резервний акаунт вони не знають.
    DuressFirst,
    /// На диску немає місця.
    NoSpace,
    /// Інше.
    Failed,
    /// Людина передумала.
    Closed,
}

const REFUSALS: [GuardRefusal; 11] = [
    GuardRefusal::WrongPassword,
    GuardRefusal::TooEarly,
    GuardRefusal::TooShort,
    GuardRefusal::TooLong,
    GuardRefusal::Forbidden,
    GuardRefusal::InUse,
    GuardRefusal::Unavailable,
    GuardRefusal::DuressFirst,
    GuardRefusal::NoSpace,
    GuardRefusal::Failed,
    GuardRefusal::Closed,
];

/// Хто входить зараз.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entering {
    /// Ніхто: на екрані акаунт.
    Nobody,
    /// Людина — у свій акаунт.
    Own,
    /// У резервний.
    Reserve,
}

const ENTERINGS: [Entering; 3] = [Entering::Nobody, Entering::Own, Entering::Reserve];

/// Рядок списку акаунтів.
#[derive(Clone, PartialEq, Eq)]
pub struct AccountRow {
    /// Номер для [`GuardAsk::Switch`]. Діє, поки профіль відкрито.
    pub slot: u8,
    /// Скільки непрочитаного поза архівом.
    pub unread: u32,
    /// Є вхід, якого ніхто не підтвердив.
    pub alert: bool,
    /// Ім'я власника.
    pub name: String,
}

/// Акаунти відкритого профілю. Резервний серед них нічим не позначено: чий він, каже лише екран
/// безпеки — [`GuardNews::Reserve`].
#[derive(Clone, PartialEq, Eq)]
pub struct Accounts {
    /// Який на екрані. Під час входу такого номера в `rows` ще немає.
    pub shown: u8,
    /// Чий вхід на екрані.
    pub entering: Entering,
    /// Більше не додати.
    pub full: bool,
    /// Самі акаунти.
    pub rows: Vec<AccountRow>,
}

/// Що сталося з акаунтом.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountEvent {
    /// Акаунтів уже стільки, скільки можна.
    Full,
    /// Цей акаунт тут уже є: другий вхід скасовано.
    Same,
    /// Сесію завершено — з іншого пристрою чи самим Telegram: акаунт звідси зник.
    Lost,
}

const ACCOUNT_EVENTS: [AccountEvent; 3] =
    [AccountEvent::Full, AccountEvent::Same, AccountEvent::Lost];

/// Пристрій, з якого ввійшли в акаунт. Рядки — від сервера.
#[derive(Clone, PartialEq, Eq)]
pub struct Device {
    /// Номер сесії.
    pub id: i64,
    /// Це він і є.
    pub current: bool,
    /// Нещодавній вхід, якого ніхто не підтвердив.
    pub unconfirmed: bool,
    /// Пароля ще не ввели.
    pub half: bool,
    /// Назва пристрою.
    pub name: String,
    /// Застосунок і його версія.
    pub app: String,
    /// Система.
    pub system: String,
    /// Країна й місто за IP-адресою.
    pub place: String,
    /// IP-адреса.
    pub address: String,
    /// Коли востаннє був у мережі, Unix-час.
    pub seen: i64,
}

/// Чому з пристроями не вийшло.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceRefusal {
    /// Немає зв'язку.
    Offline,
    /// Сервер просить зачекати.
    TooMany,
    /// Цей вхід надто свіжий: завершувати чужі сесії сервер дозволить за добу.
    TooFresh,
    /// Інше.
    Failed,
}

const DEVICE_REFUSALS: [DeviceRefusal; 4] = [
    DeviceRefusal::Offline,
    DeviceRefusal::TooMany,
    DeviceRefusal::TooFresh,
    DeviceRefusal::Failed,
];

/// Що ядро каже про безпеку. Лише екрану відкритого профілю.
#[derive(Clone, PartialEq, Eq)]
pub enum GuardNews {
    /// Зроблено. Каже це вже свіжому процесу UI, а не тому, в якому набирали пароль.
    Done {
        /// Що саме.
        what: GuardDone,
        /// Старий заголовок міг лишитись на диску: він відкривається тим, чим відкривався.
        old_left: bool,
    },
    /// Не зроблено.
    Refused {
        /// Чому.
        why: GuardRefusal,
        /// Скільки мілісекунд до наступної спроби.
        wait_ms: u32,
    },
    /// Чий резервний акаунт; `None` — у нього ще не ввійшли.
    Reserve(Option<String>),
    /// Після скількох невдалих спроб усе стирається; 0 — ніколи.
    ErasesAfter(u8),
    /// Пристрої акаунта: на прохання й щоразу, як вони зміняться.
    Devices(Vec<Device>),
    /// Дія з пристроями не вдалась.
    DeviceRefused {
        /// Чому.
        why: DeviceRefusal,
        /// Скільки секунд чекати; 0 — не треба.
        wait: u32,
    },
    /// Чи варто нагадати про хмарний пароль і чи його справді немає.
    TwoFactor {
        /// Пароля немає.
        missing: bool,
        /// Нагадати зараз.
        remind: bool,
    },
    /// Список акаунтів: щоразу, як він зміниться.
    Accounts(Accounts),
    /// На екрані інший акаунт або вхід: далі все — про нього, а все про попередній забути.
    Switched,
    /// Що сталося з акаунтом.
    Notice {
        /// Що саме.
        what: AccountEvent,
        /// Чий він, якщо відомо.
        name: String,
    },
}

impl<'a> GuardAsk<'a> {
    pub(crate) const fn kind(self) -> u16 {
        match self {
            Self::ChangePassword { .. } => CHANGE_PASSWORD,
            Self::AddDuress { .. } => ADD_DURESS,
            Self::RemoveDuress { .. } => REMOVE_DURESS,
            Self::CreateHidden { .. } => CREATE_HIDDEN,
            Self::Reserve { .. } => RESERVE,
            Self::Switch(_) => SWITCH,
            Self::EraseAfter { .. } => ERASE_AFTER,
            Self::EndDevice(_) => END_DEVICE,
            Self::ConfirmDevice(_) => CONFIRM_DEVICE,
            Self::Devices
            | Self::EndOthers
            | Self::RemindLater
            | Self::AddAccount
            | Self::Arrived
            | Self::Left => PLAIN,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            CHANGE_PASSWORD | ADD_DURESS | CREATE_HIDDEN => Some(TWO_PASSWORDS_MAX),
            REMOVE_DURESS | RESERVE => Some(PASSWORD_MAX),
            ERASE_AFTER => Some(1 + PASSWORD_MAX),
            PLAIN | SWITCH => Some(1),
            END_DEVICE | CONFIRM_DEVICE => Some(8),
            _ => None,
        }
    }

    pub(crate) const fn is_secret(kind: u16) -> bool {
        matches!(
            kind,
            CHANGE_PASSWORD | ADD_DURESS | REMOVE_DURESS | CREATE_HIDDEN | RESERVE | ERASE_AFTER
        )
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'a>) -> Result<Self, WireError> {
        Ok(match kind {
            CHANGE_PASSWORD => {
                let (current, new) = passwords(r)?;
                Self::ChangePassword { current, new }
            }
            ADD_DURESS => {
                let (log_out, end_others) = (r.bool()?, r.bool()?);
                let (current, new) = passwords(r)?;
                Self::AddDuress {
                    log_out,
                    end_others,
                    current,
                    new,
                }
            }
            REMOVE_DURESS => Self::RemoveDuress { current: r.text()? },
            CREATE_HIDDEN => {
                let (current, new) = passwords(r)?;
                Self::CreateHidden { current, new }
            }
            RESERVE => Self::Reserve { current: r.text()? },
            SWITCH => Self::Switch(r.u8()?),
            ERASE_AFTER => Self::EraseAfter {
                times: r.u8()?,
                current: r.text()?,
            },
            END_DEVICE => Self::EndDevice(r.i64()?),
            CONFIRM_DEVICE => Self::ConfirmDevice(r.i64()?),
            PLAIN => by_code(&PLAINS, r.u8()?)?,
            _ => return Err(WireError::Kind),
        })
    }

    /// Початок тіла й паролі після нього: їх у проміжний буфер не копіюємо.
    pub(crate) fn write(self) -> Result<(Vec<u8>, [&'a str; 2]), WireError> {
        let mut head = Vec::new();
        let texts = match self {
            Self::AddDuress {
                log_out,
                end_others,
                current,
                new,
            } => {
                head.extend([log_out, end_others].map(u8::from));
                two(&mut head, current, new)?
            }
            Self::ChangePassword { current, new } | Self::CreateHidden { current, new } => {
                two(&mut head, current, new)?
            }
            Self::RemoveDuress { current } | Self::Reserve { current } => [current, ""],
            Self::EraseAfter { times, current } => {
                head.push(times);
                [current, ""]
            }
            Self::Switch(slot) => {
                head.push(slot);
                ["", ""]
            }
            Self::EndDevice(id) | Self::ConfirmDevice(id) => {
                head.extend(id.to_le_bytes());
                ["", ""]
            }
            Self::Devices
            | Self::EndOthers
            | Self::RemindLater
            | Self::AddAccount
            | Self::Arrived
            | Self::Left => {
                head.push(code(&PLAINS, &self)?);
                ["", ""]
            }
        };
        Ok((head, texts))
    }
}

/// Довжина першого, перший і другий до кінця тіла.
fn passwords<'a>(r: &mut Reader<'a>) -> Result<(&'a str, &'a str), WireError> {
    let current = r.borrowed(PASSWORD_MAX)?;
    let new = r.text()?;
    if new.len() > PASSWORD_MAX {
        return Err(WireError::Length);
    }
    Ok((current, new))
}

fn two<'a>(head: &mut Vec<u8>, current: &'a str, new: &'a str) -> Result<[&'a str; 2], WireError> {
    let len = u16::try_from(current.len()).map_err(|_| WireError::Length)?;
    if current.len().max(new.len()) > PASSWORD_MAX {
        return Err(WireError::Length);
    }
    head.extend(len.to_le_bytes());
    Ok([current, new])
}

impl Accounts {
    /// Прапорці, скільки рядків і самі рядки: номер, лічильник, позначка й ім'я.
    const MAX: usize = 4 + ACCOUNTS_MAX * (1 + 4 + 1 + 2 + SHOWN_TEXT_MAX);

    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let shown = r.u8()?;
        let entering = by_code(&ENTERINGS, r.u8()?)?;
        let full = r.bool()?;
        let count = r.u8()?;
        if usize::from(count) > ACCOUNTS_MAX {
            return Err(WireError::Length);
        }
        let row = |_| {
            Ok(AccountRow {
                slot: r.u8()?,
                unread: r.u32()?,
                alert: r.bool()?,
                name: r.string(SHOWN_TEXT_MAX)?,
            })
        };
        Ok(Self {
            shown,
            entering,
            full,
            rows: (0..count).map(row).collect::<Result<_, _>>()?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        let count = u8::try_from(self.rows.len()).map_err(|_| WireError::Length)?;
        if self.rows.len() > ACCOUNTS_MAX {
            return Err(WireError::Length);
        }
        let entering = code(&ENTERINGS, &self.entering)?;
        body.extend([self.shown, entering, u8::from(self.full), count]);
        self.rows.iter().try_for_each(|row| {
            body.push(row.slot);
            body.extend(row.unread.to_le_bytes());
            body.push(row.alert.into());
            put_text(body, &row.name, SHOWN_TEXT_MAX)
        })
    }
}

impl Device {
    /// Номер, прапорці, час і п'ять рядків.
    const MAX: usize = 8 + 3 + 8 + 5 * (2 + DEVICE_TEXT_MAX);

    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            id: r.i64()?,
            current: r.bool()?,
            unconfirmed: r.bool()?,
            half: r.bool()?,
            seen: r.i64()?,
            name: r.string(DEVICE_TEXT_MAX)?,
            app: r.string(DEVICE_TEXT_MAX)?,
            system: r.string(DEVICE_TEXT_MAX)?,
            place: r.string(DEVICE_TEXT_MAX)?,
            address: r.string(DEVICE_TEXT_MAX)?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.id.to_le_bytes());
        body.extend([self.current, self.unconfirmed, self.half].map(u8::from));
        body.extend(self.seen.to_le_bytes());
        [
            &self.name,
            &self.app,
            &self.system,
            &self.place,
            &self.address,
        ]
        .into_iter()
        .try_for_each(|text| put_text(body, text, DEVICE_TEXT_MAX))
    }
}

impl GuardNews {
    pub(crate) const fn kind(&self) -> u16 {
        match self {
            Self::Done { .. } => DONE,
            Self::Refused { .. } => REFUSED,
            Self::Reserve(_) => RESERVE_NAME,
            Self::ErasesAfter(_) => ERASES_AFTER,
            Self::Devices(_) => DEVICE_LIST,
            Self::DeviceRefused { .. } => DEVICE_REFUSED,
            Self::TwoFactor { .. } => TWO_FACTOR,
            Self::Accounts(_) => ACCOUNTS,
            Self::Switched => SWITCHED,
            Self::Notice { .. } => ACCOUNT_NOTICE,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            DONE | TWO_FACTOR => Some(2),
            REFUSED | DEVICE_REFUSED => Some(5),
            RESERVE_NAME | ACCOUNT_NOTICE => Some(1 + SHOWN_TEXT_MAX),
            ERASES_AFTER => Some(1),
            DEVICE_LIST => Some(1 + DEVICES_MAX * Device::MAX),
            ACCOUNTS => Some(Accounts::MAX),
            SWITCHED => Some(0),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match kind {
            DONE => Self::Done {
                what: by_code(&DEEDS, r.u8()?)?,
                old_left: r.bool()?,
            },
            REFUSED => Self::Refused {
                why: by_code(&REFUSALS, r.u8()?)?,
                wait_ms: r.u32()?,
            },
            RESERVE_NAME => {
                let there = r.bool()?;
                Self::Reserve(if there {
                    Some(r.text()?.to_owned())
                } else {
                    None
                })
            }
            ERASES_AFTER => Self::ErasesAfter(r.u8()?),
            DEVICE_LIST => {
                let count = r.u8()?;
                if usize::from(count) > DEVICES_MAX {
                    return Err(WireError::Length);
                }
                let devices = (0..count).map(|_| Device::read(r));
                Self::Devices(devices.collect::<Result<_, _>>()?)
            }
            DEVICE_REFUSED => Self::DeviceRefused {
                why: by_code(&DEVICE_REFUSALS, r.u8()?)?,
                wait: r.u32()?,
            },
            TWO_FACTOR => Self::TwoFactor {
                missing: r.bool()?,
                remind: r.bool()?,
            },
            ACCOUNTS => Self::Accounts(Accounts::read(r)?),
            SWITCHED => Self::Switched,
            ACCOUNT_NOTICE => Self::Notice {
                what: by_code(&ACCOUNT_EVENTS, r.u8()?)?,
                name: r.text()?.to_owned(),
            },
            _ => return Err(WireError::Kind),
        })
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Done { what, old_left } => {
                body.extend([code(&DEEDS, what)?, u8::from(*old_left)]);
            }
            Self::Refused { why, wait_ms } => {
                body.push(code(&REFUSALS, why)?);
                body.extend(wait_ms.to_le_bytes());
            }
            Self::Reserve(name) => {
                body.push(name.is_some().into());
                body.extend(name.iter().flat_map(|name| name.bytes()));
            }
            Self::ErasesAfter(times) => body.push(*times),
            Self::Devices(devices) => {
                let count = u8::try_from(devices.len()).map_err(|_| WireError::Length)?;
                if devices.len() > DEVICES_MAX {
                    return Err(WireError::Length);
                }
                body.push(count);
                devices.iter().try_for_each(|device| device.write(body))?;
            }
            Self::DeviceRefused { why, wait } => {
                body.push(code(&DEVICE_REFUSALS, why)?);
                body.extend(wait.to_le_bytes());
            }
            Self::TwoFactor { missing, remind } => {
                body.extend([*missing, *remind].map(u8::from));
            }
            Self::Accounts(accounts) => accounts.write(body)?,
            Self::Switched => {}
            Self::Notice { what, name } => {
                body.push(code(&ACCOUNT_EVENTS, what)?);
                body.extend(name.as_bytes());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod samples {
    use super::*;

    pub(crate) fn asks() -> Vec<GuardAsk<'static>> {
        let (current, new) = ("поточний", "новий");
        vec![
            GuardAsk::ChangePassword { current, new },
            GuardAsk::AddDuress {
                log_out: true,
                end_others: false,
                current,
                new,
            },
            GuardAsk::RemoveDuress { current },
            GuardAsk::CreateHidden { current, new },
            GuardAsk::Reserve { current },
            GuardAsk::Switch(3),
            GuardAsk::EraseAfter { times: 10, current },
            GuardAsk::EndDevice(-5),
            GuardAsk::ConfirmDevice(7),
        ]
        .into_iter()
        .chain(PLAINS)
        .collect()
    }

    /// Найдовший: `limit` мусить його пропустити.
    fn device(id: i64) -> Device {
        let text = "x".repeat(DEVICE_TEXT_MAX);
        Device {
            id,
            current: true,
            unconfirmed: false,
            half: true,
            name: text.clone(),
            app: text.clone(),
            system: text.clone(),
            place: text.clone(),
            address: text,
            seen: 1_766_000_000,
        }
    }

    pub(crate) fn news() -> Vec<GuardNews> {
        let mut all: Vec<_> = DEEDS
            .map(|what| GuardNews::Done {
                what,
                old_left: true,
            })
            .into();
        all.extend(REFUSALS.map(|why| GuardNews::Refused { why, wait_ms: 5 }));
        let name = || "x".repeat(SHOWN_TEXT_MAX);
        all.extend([None, Some(name())].map(GuardNews::Reserve));
        all.push(GuardNews::Switched);
        all.extend(ACCOUNT_EVENTS.map(|what| GuardNews::Notice { what, name: name() }));
        all.extend(ENTERINGS.map(|entering| {
            let row = |slot| AccountRow {
                slot,
                unread: 1_000_000,
                alert: slot % 2 == 0,
                name: name(),
            };
            GuardNews::Accounts(Accounts {
                shown: 3,
                entering,
                full: true,
                rows: (0..7).map(row).collect(),
            })
        }));
        all.extend(DEVICE_REFUSALS.map(|why| GuardNews::DeviceRefused { why, wait: 6 }));
        all.push(GuardNews::ErasesAfter(10));
        all.push(GuardNews::Devices(Vec::new()));
        all.push(GuardNews::Devices((1..=100).map(device).collect()));
        all.push(GuardNews::TwoFactor {
            missing: true,
            remind: false,
        });
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Два найдовші паролі влазять, а довший не йде жодним боком.
    #[test]
    fn two_passwords_have_one_limit_each() {
        let (fits, long) = ("x".repeat(PASSWORD_MAX), "x".repeat(PASSWORD_MAX + 1));
        for (current, new, good) in [
            (&fits, &fits, true),
            (&long, &fits, false),
            (&fits, &long, false),
        ] {
            let ask = GuardAsk::ChangePassword { current, new };
            assert_eq!(ask.write().is_ok(), good);
        }
        // Другий довший за межу, хоч усе тіло й менше за свою.
        let body = [&[0, 0], long.as_bytes()].concat();
        let read = GuardAsk::read(CHANGE_PASSWORD, &mut Reader::new(&body));
        assert!(matches!(read, Err(WireError::Length)));
    }

    #[test]
    fn no_reserve_carries_no_name() {
        let mut body = Vec::new();
        GuardNews::Reserve(None).write(&mut body).unwrap();
        body.push(b'x');
        let mut r = Reader::new(&body);
        // Зайвий байт лишається, і кадр не приймуть.
        assert!(GuardNews::read(RESERVE_NAME, &mut r).is_ok() && r.end().is_err());
    }

    /// Рядків більше, ніж акаунтів буває, не прийме жоден бік.
    #[test]
    fn the_list_of_accounts_has_a_limit() {
        let row = AccountRow {
            slot: 1,
            unread: 0,
            alert: false,
            name: String::new(),
        };
        let accounts = Accounts {
            shown: 1,
            entering: Entering::Nobody,
            full: false,
            rows: vec![row; ACCOUNTS_MAX + 1],
        };
        assert!(accounts.write(&mut Vec::new()).is_err());
        let body = [1, 0, 0, 8];
        let read = Accounts::read(&mut Reader::new(&body));
        assert!(matches!(read, Err(WireError::Length)));
    }
}
