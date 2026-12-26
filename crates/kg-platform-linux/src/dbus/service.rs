//! Служба на сесійній шині користувача: знайти, за потреби запустити й помітити, що її власник
//! змінився. Спільне для порталу й сповіщень.

use std::path::Path;
use std::time::Duration;

use rustix::io::Errno;
use rustix::process::geteuid;

use super::conn::{BUS_NAME, BusError, Connection, Received};
use super::wire::{Kind, Message, Type, Value};

const BUS_PATH: &str = "/org/freedesktop/DBus";

/// Скільки чекати на кожен крок: автентифікацію, запуск служби, її відповідь на виклик.
pub(crate) const TIMEOUT: Duration = Duration::from_secs(5);

/// Чому служби немає.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ServiceError {
    /// Сесійної шини чи служби на ній немає, і запустити її шина не може.
    Unavailable,
    /// Сокет сесійної шини слухає інший користувач.
    NotOurs,
    Bus(BusError),
}

impl From<BusError> for ServiceError {
    fn from(e: BusError) -> Self {
        Self::Bus(e)
    }
}

/// З'єднання й унікальне ім'я власника служби `name`. На зміну власника вже підписано.
pub(crate) fn attach(bus: &Path, name: &str) -> Result<(Connection, String), ServiceError> {
    let mut conn = Connection::connect(bus, TIMEOUT).map_err(|e| match e {
        BusError::Os(c)
            if c == Errno::NOENT.raw_os_error() || c == Errno::CONNREFUSED.raw_os_error() =>
        {
            ServiceError::Unavailable
        }
        e => ServiceError::Bus(e),
    })?;
    if conn.peer_uid()? != geteuid().as_raw() {
        return Err(ServiceError::NotOurs);
    }
    // Службу запускає сама шина, коли вона вперше потрібна. Робимо це до підписки на зміну
    // власника, щоб її поява не виглядала підміною.
    if owner(&mut conn, name) == Err(BusError::NoOwner) {
        let start = vec![Value::Str(name.into()), Value::U32(0)];
        match call_bus(&mut conn, "StartServiceByName", start) {
            Ok(_) => {}
            Err(BusError::Call) => return Err(ServiceError::Unavailable),
            Err(e) => return Err(e.into()),
        }
    }
    // Спершу підписка, потім питання: так зміна власника між ними не загубиться.
    add_match(
        &mut conn,
        &format!(
            "type='signal',sender='{BUS_NAME}',interface='{BUS_NAME}',member='NameOwnerChanged',arg0='{name}'"
        ),
    )?;
    let owner = owner(&mut conn, name).map_err(|e| match e {
        BusError::NoOwner => ServiceError::Unavailable,
        e => ServiceError::Bus(e),
    })?;
    Ok((conn, owner))
}

/// Чи каже повідомлення, що служба `name` вже не в `owner`.
pub(crate) fn owner_changed(m: &Message, name: &str, owner: &str) -> bool {
    m.kind == Kind::Signal
        && m.sender() == Some(BUS_NAME)
        && m.interface() == Some(BUS_NAME)
        && m.member() == Some("NameOwnerChanged")
        && matches!(
            m.body.as_slice(),
            [Value::Str(changed), Value::Str(_), Value::Str(new)]
                if changed == name && new != owner
        )
}

/// Унікальне ім'я поточного власника служби.
fn owner(conn: &mut Connection, name: &str) -> Result<String, BusError> {
    let r = call_bus(conn, "GetNameOwner", vec![Value::Str(name.into())])?;
    match r.message.body.as_slice() {
        [Value::Str(owner)] => Ok(owner.clone()),
        _ => Err(BusError::Unexpected),
    }
}

pub(crate) fn add_match(conn: &mut Connection, rule: &str) -> Result<(), BusError> {
    call_bus(conn, "AddMatch", vec![Value::Str(rule.into())]).map(|_| ())
}

/// Виклик самої шини.
pub(crate) fn call_bus(
    conn: &mut Connection,
    member: &str,
    body: Vec<Value>,
) -> Result<Received, BusError> {
    conn.call(
        Message::method_call(BUS_NAME, BUS_PATH, BUS_NAME, member, body),
        BUS_NAME,
        TIMEOUT,
    )
}

/// Словник параметрів `a{sv}`.
pub(crate) fn options(entries: Vec<(&str, Value)>) -> Value {
    let entry = Type::DictEntry(Box::new(Type::Basic(b's')), Box::new(Type::Variant));
    let entries = entries.into_iter().map(|(key, value)| {
        Value::DictEntry(
            Box::new(Value::Str(key.into())),
            Box::new(Value::Variant(Box::new(value))),
        )
    });
    Value::Array(entry, entries.collect())
}
