//! Спільне для всіх акаунтів: ключі, з'єднання й вхід. Решту веде [`World`] кожного.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::Sender;

use grammers_crypto::AuthKey;
use grammers_tl_types::{Serializable, enums, functions, types};

use crate::files::HOME;
use crate::say;
use crate::world::{Answer, KeyId, Push, World, config, parse, refuse};

/// Код входу; решту сервер відхиляє.
const CODE: &str = "12345";

pub struct Server {
    /// Нове з'єднання ще не каже, чиє воно: новини відбирає саме.
    links: Vec<Sender<(usize, Push)>>,
    pub sessions: HashSet<i64>,
    keys: HashMap<KeyId, AuthKey>,
    /// Тимчасовий ключ → постійний.
    bound: HashMap<KeyId, KeyId>,
    worlds: Vec<World>,
    /// Казати про з'єднання повз підставний проксі.
    pub only_proxy: bool,
}

impl Server {
    pub fn new() -> Self {
        Self {
            links: Vec::new(),
            sessions: HashSet::new(),
            keys: HashMap::new(),
            bound: HashMap::new(),
            worlds: vec![
                World::crowded(),
                World::quiet(8, "Друга"),
                World::quiet(9, "Запасна"),
            ],
            only_proxy: false,
        }
    }

    /// Рядок від того, хто керує; `@1 ` чи `@2 ` на початку — про інший акаунт.
    pub fn command(&mut self, line: &str) -> Option<()> {
        if line == "only-proxy" {
            self.only_proxy = true;
            return Some(());
        }
        let (number, line) = match line.strip_prefix('@') {
            Some(rest) => rest.split_once(' ')?,
            None => ("0", line),
        };
        let number: usize = number.parse().ok()?;
        let world = self.worlds.get_mut(number)?;
        let done = world.command(line);
        self.deliver();
        done
    }

    /// Відкладене, час якого настав.
    pub fn tick(&mut self) {
        for world in &mut self.worlds {
            world.deliver_later(None);
        }
        self.deliver();
    }

    pub fn link(&mut self, link: Sender<(usize, Push)>) {
        self.links.push(link);
    }

    fn deliver(&mut self) {
        for (number, world) in self.worlds.iter_mut().enumerate() {
            for push in std::mem::take(&mut world.pushes) {
                self.links
                    .retain(|link| link.send((number, push.clone())).is_ok());
            }
        }
    }

    pub fn key(&self, id: KeyId) -> Option<AuthKey> {
        self.keys.get(&id).cloned()
    }

    pub fn meet(&mut self, key: AuthKey) {
        self.keys.insert(key.key_id(), key);
    }

    /// Чий це ключ; `None` — ним ніхто не ввійшов.
    pub fn owner(&self, id: KeyId) -> Option<usize> {
        let permanent = self.bound.get(&id)?;
        let mut worlds = self.worlds.iter();
        worlds.position(|world| world.trusted.contains(permanent))
    }

    pub fn world(&mut self, number: usize) -> Option<&mut World> {
        self.worlds.get_mut(number)
    }

    /// `None` — сервер мовчить.
    pub fn answer(&mut self, key: KeyId, body: &[u8]) -> Option<Answer> {
        if let Some(bind) = parse::<functions::auth::BindTempAuthKey>(body) {
            self.bound.insert(key, bind.perm_auth_key_id.to_le_bytes());
            return Some(Ok(true.to_bytes()));
        }
        if parse::<functions::help::GetConfig>(body).is_some() {
            return Some(Ok(config()));
        }
        if parse::<functions::help::GetNearestDc>(body).is_some() {
            let nearest = types::NearestDc {
                country: "UA".to_owned(),
                this_dc: HOME,
                nearest_dc: HOME,
            };
            return Some(Ok(enums::NearestDc::Dc(nearest).to_bytes()));
        }
        if let Some(answer) = self.log_in(key, body) {
            return Some(answer);
        }
        let permanent = self.bound.get(&key).copied();
        let world = self.owner(key).and_then(|number| self.world(number));
        let Some((world, permanent)) = world.zip(permanent) else {
            say("asked by a stranger");
            return Some(refuse(401, "AUTH_KEY_UNREGISTERED"));
        };
        let answer = world.answer(permanent, body);
        self.deliver();
        answer
    }

    fn log_in(&mut self, key: KeyId, body: &[u8]) -> Option<Answer> {
        if parse::<functions::auth::SendCode>(body).is_some() {
            let kind = types::auth::SentCodeTypeApp { length: 5 };
            let code: enums::auth::SentCode = types::auth::SentCode {
                r#type: kind.into(),
                phone_code_hash: "hash".to_owned(),
                next_type: None,
                timeout: None,
            }
            .into();
            return Some(Ok(code.to_bytes()));
        }
        let permanent = self.bound.get(&key).copied();
        if let Some(guest) = parse::<functions::auth::ImportAuthorization>(body) {
            // У квитку — лише номер датацентру.
            let dc = i32::from_le_bytes(*guest.bytes.first_chunk()?);
            let mut worlds = self.worlds.iter_mut();
            let world = worlds.find(|world| world.me == guest.id)?;
            say(&format!("imported {dc}"));
            world.trusted.insert(permanent?);
            world.guests.insert(permanent?, dc);
            return Some(world.welcome());
        }
        let typed = parse::<functions::auth::SignIn>(body)?;
        if typed.phone_code.as_deref() != Some(CODE) {
            return Some(refuse(400, "PHONE_CODE_INVALID"));
        }
        // Хто входить, каже остання цифра номера.
        let last = typed.phone_number.chars().last()?.to_digit(10)?;
        let world: &mut World = self.worlds.get_mut(usize::try_from(last).ok()?)?;
        world.trusted.insert(permanent?);
        say("log-in");
        Some(world.welcome())
    }
}
