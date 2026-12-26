//! Екран безпеки з типів `kg_ipc` у типи Dart.

use kg_ipc::{
    AccountEvent, Accounts, Device, DeviceRefusal, Entering, GuardDone, GuardNews, GuardRefusal,
};

use crate::api::{
    AccountInfo, AccountNoticeInfo, AccountNoticeWhat, AccountsInfo, DeviceInfo, DeviceRefusedInfo,
    DeviceRefusedWhy, EnteringWhere, FromCore, GuardDoneInfo, GuardDoneWhat, GuardRefusedInfo,
    GuardRefusedWhy, ReserveInfo, TwoFactorInfo,
};

pub(crate) fn show(news: GuardNews, event: &mut FromCore) {
    match news {
        GuardNews::Done { what, old_left } => {
            event.guard_done = Some(GuardDoneInfo {
                what: done(what),
                old_left,
            });
        }
        GuardNews::Refused { why, wait_ms } => {
            event.guard_refused = Some(GuardRefusedInfo {
                why: refused(why),
                wait_ms,
            });
        }
        GuardNews::Reserve(name) => event.reserve = Some(ReserveInfo { name }),
        GuardNews::Accounts(all) => event.accounts = Some(accounts(all)),
        GuardNews::Switched => {
            // Номери чатів і повідомлень у різних акаунтів збігаються.
            crate::pictures::forget();
            crate::moving::forget();
            // Недописане ядро кинуло мовчки.
            crate::screens::lens_off();
            event.switched = Some(true);
        }
        GuardNews::Notice { what, name } => {
            event.account_notice = Some(AccountNoticeInfo {
                what: notice(what),
                name,
            });
        }
        GuardNews::ErasesAfter(times) => event.erases_after = Some(times),
        GuardNews::Devices(devices) => {
            event.devices = Some(devices.into_iter().map(device).collect());
        }
        GuardNews::DeviceRefused { why, wait } => {
            event.device_refused = Some(DeviceRefusedInfo {
                why: device_refused(why),
                wait,
            });
        }
        GuardNews::TwoFactor { missing, remind } => {
            event.two_factor = Some(TwoFactorInfo { missing, remind });
        }
    }
}

const fn done(what: GuardDone) -> GuardDoneWhat {
    match what {
        GuardDone::PasswordChanged => GuardDoneWhat::PasswordChanged,
        GuardDone::DuressAdded => GuardDoneWhat::DuressAdded,
        GuardDone::DuressRemoved => GuardDoneWhat::DuressRemoved,
        GuardDone::HiddenCreated => GuardDoneWhat::HiddenCreated,
        GuardDone::ReserveReady => GuardDoneWhat::ReserveReady,
        GuardDone::LimitChanged => GuardDoneWhat::LimitChanged,
    }
}

const fn refused(why: GuardRefusal) -> GuardRefusedWhy {
    match why {
        GuardRefusal::WrongPassword => GuardRefusedWhy::WrongPassword,
        GuardRefusal::TooEarly => GuardRefusedWhy::TooEarly,
        GuardRefusal::TooShort => GuardRefusedWhy::TooShort,
        GuardRefusal::TooLong => GuardRefusedWhy::TooLong,
        GuardRefusal::Forbidden => GuardRefusedWhy::Forbidden,
        GuardRefusal::InUse => GuardRefusedWhy::InUse,
        GuardRefusal::Unavailable => GuardRefusedWhy::Unavailable,
        GuardRefusal::DuressFirst => GuardRefusedWhy::DuressFirst,
        GuardRefusal::NoSpace => GuardRefusedWhy::NoSpace,
        GuardRefusal::Failed => GuardRefusedWhy::Failed,
        GuardRefusal::Closed => GuardRefusedWhy::Closed,
    }
}

fn accounts(all: Accounts) -> AccountsInfo {
    let row = |row: kg_ipc::AccountRow| AccountInfo {
        slot: row.slot,
        unread: row.unread,
        alert: row.alert,
        name: row.name,
    };
    AccountsInfo {
        shown: all.shown,
        entering: match all.entering {
            Entering::Nobody => EnteringWhere::Nobody,
            Entering::Own => EnteringWhere::Own,
            Entering::Reserve => EnteringWhere::Reserve,
        },
        full: all.full,
        rows: all.rows.into_iter().map(row).collect(),
    }
}

const fn notice(what: AccountEvent) -> AccountNoticeWhat {
    match what {
        AccountEvent::Full => AccountNoticeWhat::Full,
        AccountEvent::Same => AccountNoticeWhat::Same,
        AccountEvent::Lost => AccountNoticeWhat::Lost,
    }
}

fn device(device: Device) -> DeviceInfo {
    DeviceInfo {
        id: device.id,
        current: device.current,
        unconfirmed: device.unconfirmed,
        half: device.half,
        name: device.name,
        app: device.app,
        system: device.system,
        place: device.place,
        address: device.address,
        seen: device.seen,
    }
}

const fn device_refused(why: DeviceRefusal) -> DeviceRefusedWhy {
    match why {
        DeviceRefusal::Offline => DeviceRefusedWhy::Offline,
        DeviceRefusal::TooMany => DeviceRefusedWhy::TooMany,
        DeviceRefusal::TooFresh => DeviceRefusedWhy::TooFresh,
        DeviceRefusal::Failed => DeviceRefusedWhy::Failed,
    }
}
