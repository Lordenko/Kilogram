//! Екран безпеки: паролі, інші профілі, пристрої акаунта.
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

const CHANGE_PASSWORD: u16 = 0x70;
const ADD_DURESS: u16 = 0x71;
const REMOVE_DURESS: u16 = 0x72;
const CREATE_HIDDEN: u16 = 0x73;
const RESERVE: u16 = 0x74;
const LEAVE_RESERVE: u16 = 0x75;
const ERASE_AFTER: u16 = 0x76;
const DEVICES: u16 = 0x77;
const END_DEVICE: u16 = 0x78;
const END_OTHERS: u16 = 0x79;
const CONFIRM_DEVICE: u16 = 0x7a;
const REMIND_LATER: u16 = 0x7b;

const DONE: u16 = 0x170;
const REFUSED: u16 = 0x171;
const RESERVE_STAGE: u16 = 0x172;
const ERASES_AFTER: u16 = 0x173;
const DEVICE_LIST: u16 = 0x174;
const DEVICE_REFUSED: u16 = 0x175;
const TWO_FACTOR: u16 = 0x176;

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
    /// Відкрити резервний акаунт; профілю для нього ще немає — створити. Відповідь —
    /// [`GuardNews::Reserve`].
    Reserve {
        /// Увійти в інший акаунт, хоч один уже є.
        again: bool,
        /// Поточний.
        current: &'a str,
    },
    /// Кинути вхід у резервний акаунт і повернутись до свого.
    LeaveReserve,
    /// Після скількох невдалих спроб стирати все; 0 — не стирати. Відповідь —
    /// [`GuardNews::ErasesAfter`].
    EraseAfter(u8),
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
}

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
}

const DEEDS: [GuardDone; 4] = [
    GuardDone::PasswordChanged,
    GuardDone::DuressAdded,
    GuardDone::DuressRemoved,
    GuardDone::HiddenCreated,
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
    /// Триває дзвінок.
    OnCall,
    /// На диску немає місця.
    NoSpace,
    /// Інше.
    Failed,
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
    GuardRefusal::OnCall,
    GuardRefusal::NoSpace,
    GuardRefusal::Failed,
];

/// Де зараз резервний акаунт.
#[derive(Clone, PartialEq, Eq)]
pub enum ReserveStage {
    /// Вхід у нього: далі кроки [`crate::LoginStep`] — про нього.
    Login,
    /// Він є.
    Ready {
        /// Ім'я власника.
        name: String,
    },
    /// Той самий акаунт, що й основний: під примусом він показав би те, що ховають. Вхід — спочатку.
    Same,
    /// Повернулись до свого акаунта.
    Left,
}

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
    /// Зроблено.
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
    /// Резервний акаунт.
    Reserve(ReserveStage),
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
}

impl<'a> GuardAsk<'a> {
    pub(crate) const fn kind(self) -> u16 {
        match self {
            Self::ChangePassword { .. } => CHANGE_PASSWORD,
            Self::AddDuress { .. } => ADD_DURESS,
            Self::RemoveDuress { .. } => REMOVE_DURESS,
            Self::CreateHidden { .. } => CREATE_HIDDEN,
            Self::Reserve { .. } => RESERVE,
            Self::LeaveReserve => LEAVE_RESERVE,
            Self::EraseAfter(_) => ERASE_AFTER,
            Self::Devices => DEVICES,
            Self::EndDevice(_) => END_DEVICE,
            Self::EndOthers => END_OTHERS,
            Self::ConfirmDevice(_) => CONFIRM_DEVICE,
            Self::RemindLater => REMIND_LATER,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            CHANGE_PASSWORD | ADD_DURESS | CREATE_HIDDEN => Some(TWO_PASSWORDS_MAX),
            REMOVE_DURESS => Some(PASSWORD_MAX),
            RESERVE => Some(1 + PASSWORD_MAX),
            ERASE_AFTER => Some(1),
            END_DEVICE | CONFIRM_DEVICE => Some(8),
            LEAVE_RESERVE | DEVICES | END_OTHERS | REMIND_LATER => Some(0),
            _ => None,
        }
    }

    pub(crate) const fn is_secret(kind: u16) -> bool {
        matches!(
            kind,
            CHANGE_PASSWORD | ADD_DURESS | REMOVE_DURESS | CREATE_HIDDEN | RESERVE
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
            RESERVE => Self::Reserve {
                again: r.bool()?,
                current: r.text()?,
            },
            LEAVE_RESERVE => Self::LeaveReserve,
            ERASE_AFTER => Self::EraseAfter(r.u8()?),
            DEVICES => Self::Devices,
            END_DEVICE => Self::EndDevice(r.i64()?),
            END_OTHERS => Self::EndOthers,
            CONFIRM_DEVICE => Self::ConfirmDevice(r.i64()?),
            REMIND_LATER => Self::RemindLater,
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
            Self::RemoveDuress { current } => [current, ""],
            Self::Reserve { again, current } => {
                head.push(again.into());
                [current, ""]
            }
            Self::EraseAfter(times) => {
                head.push(times);
                ["", ""]
            }
            Self::EndDevice(id) | Self::ConfirmDevice(id) => {
                head.extend(id.to_le_bytes());
                ["", ""]
            }
            Self::LeaveReserve | Self::Devices | Self::EndOthers | Self::RemindLater => ["", ""],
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

impl ReserveStage {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match r.u8()? {
            0 => Self::Login,
            1 => Self::Ready {
                name: r.text()?.to_owned(),
            },
            2 => Self::Same,
            3 => Self::Left,
            _ => return Err(WireError::Value),
        })
    }

    fn write(&self, body: &mut Vec<u8>) {
        let (stage, name) = match self {
            Self::Login => (0, ""),
            Self::Ready { name } => (1, name.as_str()),
            Self::Same => (2, ""),
            Self::Left => (3, ""),
        };
        body.push(stage);
        body.extend(name.as_bytes());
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
            Self::Reserve(_) => RESERVE_STAGE,
            Self::ErasesAfter(_) => ERASES_AFTER,
            Self::Devices(_) => DEVICE_LIST,
            Self::DeviceRefused { .. } => DEVICE_REFUSED,
            Self::TwoFactor { .. } => TWO_FACTOR,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            DONE | TWO_FACTOR => Some(2),
            REFUSED | DEVICE_REFUSED => Some(5),
            RESERVE_STAGE => Some(1 + SHOWN_TEXT_MAX),
            ERASES_AFTER => Some(1),
            DEVICE_LIST => Some(1 + DEVICES_MAX * Device::MAX),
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
            RESERVE_STAGE => Self::Reserve(ReserveStage::read(r)?),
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
            Self::Reserve(stage) => stage.write(body),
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
            GuardAsk::Reserve {
                again: true,
                current,
            },
            GuardAsk::LeaveReserve,
            GuardAsk::EraseAfter(10),
            GuardAsk::Devices,
            GuardAsk::EndDevice(-5),
            GuardAsk::EndOthers,
            GuardAsk::ConfirmDevice(7),
            GuardAsk::RemindLater,
        ]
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
        all.extend(
            [
                ReserveStage::Login,
                ReserveStage::Ready {
                    name: "x".repeat(SHOWN_TEXT_MAX),
                },
                ReserveStage::Same,
                ReserveStage::Left,
            ]
            .map(GuardNews::Reserve),
        );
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
    fn a_reserve_stage_without_a_name_carries_none() {
        let mut body = Vec::new();
        ReserveStage::Left.write(&mut body);
        body.push(b'x');
        let mut r = Reader::new(&body);
        // Зайвий байт лишається, і кадр не приймуть.
        assert!(ReserveStage::read(&mut r).is_ok() && r.end().is_err());
    }
}
