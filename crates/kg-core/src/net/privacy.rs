//! Офіційна приватність акаунта: хто бачить «востаннє в мережі» і коли ми прочитали
//! (`FEATURES.md` F09, F10; <https://core.telegram.org/api/privacy>).
//!
//! Обидва налаштування — на сервері, і міняємо ми лише те, про що просить людина. Винятки, які вона
//! задала в іншому застосунку, і решта глобальних налаштувань повертаються серверу такими, як були.
//! Правила, якого ми не зрозуміли, — теж причина відмовити: мовчки загублений виняток показав би
//! людину тому, від кого вона сховалась.

use std::collections::VecDeque;

use grammers_tl_types::{Deserializable, RemoteCall, Serializable, enums, functions, types};
use kg_ipc::{LastSeen, Privacy as Shown};

/// Чого хоче людина.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PrivacyAsk {
    Show,
    LastSeen(LastSeen),
    HideRead(bool),
}

/// Один запит.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Seen,
    Settings,
    SetSeen(LastSeen),
    HideRead(bool),
}

/// Що сервер сказав востаннє й чого ще треба спитати.
#[derive(Default)]
pub(super) struct Privacy {
    seen: Option<Rules>,
    settings: Option<types::GlobalPrivacySettings>,
    /// Решта запитів цього прохання: наступний — лише після відповіді на попередній.
    left: VecDeque<Step>,
}

struct Rules {
    all: LastSeen,
    /// Кому показувати й кому ні попри загальне правило.
    exceptions: Vec<enums::InputPrivacyRule>,
}

impl Privacy {
    /// Запити одного прохання по черзі. Зміні передує свіже читання: поки екран відкрито, людина
    /// могла змінити своє в іншому застосунку, і записане зі старого стерло б це (`AUDIT.md` C162).
    pub(super) fn plan(&mut self, ask: PrivacyAsk) -> &VecDeque<Step> {
        let (known, set) = match ask {
            PrivacyAsk::Show => (false, None),
            PrivacyAsk::LastSeen(all) => (self.settings.is_some(), Some(Step::SetSeen(all))),
            PrivacyAsk::HideRead(hide) => (self.seen.is_some(), Some(Step::HideRead(hide))),
        };
        let half = |step| match step {
            Some(Step::HideRead(_)) => [Step::Seen, Step::Settings],
            _ => [Step::Settings, Step::Seen],
        };
        // Друга половина — лише коли екран її ще не бачив.
        self.left = half(set).into_iter().skip(usize::from(known)).collect();
        self.left.extend(set);
        &self.left
    }

    /// Наступний запит.
    pub(super) fn next(&mut self) -> Option<Step> {
        self.left.pop_front()
    }

    /// Далі не питаємо.
    pub(super) fn give_up(&mut self) {
        self.left.clear();
    }

    /// `None` — не знаємо, що саме міняти.
    pub(super) fn request(&self, step: Step) -> Option<Vec<u8>> {
        let key = enums::InputPrivacyKey::StatusTimestamp;
        Some(match step {
            Step::Seen => functions::account::GetPrivacy { key }.to_bytes(),
            Step::Settings => functions::account::GetGlobalPrivacySettings {}.to_bytes(),
            Step::SetSeen(all) => {
                let rules = self.seen.as_ref()?.with(all);
                functions::account::SetPrivacy { key, rules }.to_bytes()
            }
            Step::HideRead(hide_read_marks) => {
                let settings = types::GlobalPrivacySettings {
                    hide_read_marks,
                    ..self.settings.clone()?
                };
                let settings = settings.into();
                functions::account::SetGlobalPrivacySettings { settings }.to_bytes()
            }
        })
    }

    /// `false` — відповіді не зрозуміли.
    pub(super) fn answered(&mut self, step: Step, body: &[u8]) -> bool {
        match step {
            Step::Seen | Step::SetSeen(_) => {
                let rules =
                    <functions::account::GetPrivacy as RemoteCall>::Return::from_bytes(body);
                let mut rules = rules.ok().and_then(Rules::read);
                // Винятки, зайві за нового правила, ми не надсилали. Доки на сервері рівно те, що
                // лишили ми, пам'ятаємо й решту: людина може передумати.
                if let (Some(new), Some(old)) = (&mut rules, self.seen.take())
                    && (matches!(step, Step::SetSeen(_)) || new.is_what_is_left_of(&old))
                {
                    new.exceptions = old.exceptions;
                }
                self.seen = rules;
                self.seen.is_some()
            }
            Step::Settings | Step::HideRead(_) => {
                type Settings =
                    <functions::account::GetGlobalPrivacySettings as RemoteCall>::Return;
                let settings = Settings::from_bytes(body).ok();
                self.settings = settings.map(|enums::GlobalPrivacySettings::Settings(own)| own);
                self.settings.is_some()
            }
        }
    }

    /// `None` — сервер ще не сказав усього.
    pub(super) fn shown(&self) -> Option<Shown> {
        let (seen, settings) = (self.seen.as_ref()?, self.settings.as_ref()?);
        Some(Shown {
            last_seen: seen.all,
            exceptions: seen.with(seen.all).len() > 1,
            hides_read: settings.hide_read_marks,
        })
    }
}

impl Rules {
    /// `None` — є правило, якого ми не повторимо.
    fn read(rules: enums::account::PrivacyRules) -> Option<Self> {
        use enums::{InputPrivacyRule as In, PrivacyRule as Out};
        let enums::account::PrivacyRules::Rules(types::account::PrivacyRules {
            rules, users, ..
        }) = rules;
        let people = |ids: Vec<i64>| {
            let one = |id: i64| {
                users.iter().find_map(|user| match user {
                    enums::User::User(user) if user.id == id => Some(types::InputUser {
                        user_id: id,
                        access_hash: user.access_hash?,
                    }),
                    _ => None,
                })
            };
            let all = ids.into_iter().map(|id| Some(one(id)?.into()));
            all.collect::<Option<Vec<enums::InputUser>>>()
        };
        // Без жодного загального правила сервер не показує нікому.
        let mut all = LastSeen::Nobody;
        let mut exceptions = Vec::new();
        for rule in rules {
            exceptions.push(match rule {
                Out::PrivacyValueAllowAll => {
                    all = LastSeen::Everybody;
                    continue;
                }
                Out::PrivacyValueAllowContacts => {
                    all = LastSeen::Contacts;
                    continue;
                }
                Out::PrivacyValueDisallowAll => {
                    all = LastSeen::Nobody;
                    continue;
                }
                Out::PrivacyValueAllowUsers(own) => {
                    let users = people(own.users)?;
                    In::InputPrivacyValueAllowUsers(types::InputPrivacyValueAllowUsers { users })
                }
                Out::PrivacyValueDisallowUsers(own) => {
                    let users = people(own.users)?;
                    In::InputPrivacyValueDisallowUsers(types::InputPrivacyValueDisallowUsers {
                        users,
                    })
                }
                Out::PrivacyValueAllowChatParticipants(own) => {
                    let chats = own.chats;
                    In::InputPrivacyValueAllowChatParticipants(
                        types::InputPrivacyValueAllowChatParticipants { chats },
                    )
                }
                Out::PrivacyValueDisallowChatParticipants(own) => {
                    let chats = own.chats;
                    In::InputPrivacyValueDisallowChatParticipants(
                        types::InputPrivacyValueDisallowChatParticipants { chats },
                    )
                }
                Out::PrivacyValueDisallowContacts => In::InputPrivacyValueDisallowContacts,
                Out::PrivacyValueAllowCloseFriends => In::InputPrivacyValueAllowCloseFriends,
                Out::PrivacyValueAllowPremium => In::InputPrivacyValueAllowPremium,
                Out::PrivacyValueAllowBots => In::InputPrivacyValueAllowBots,
                Out::PrivacyValueDisallowBots => In::InputPrivacyValueDisallowBots,
            });
        }
        Some(Self { all, exceptions })
    }

    /// Чи це те саме, що сервер мав би після нашого останнього запиту.
    fn is_what_is_left_of(&self, old: &Self) -> bool {
        let (new, old) = (self.with(self.all), old.with(self.all));
        new.len() == old.len() && new.iter().all(|rule| old.contains(rule))
    }

    /// Правила для сервера: спершу винятки, загальне — останнім, як в офіційних застосунках. Те,
    /// що нічого не міняє, — «показувати цим», коли видно всім, — сервер не прийняв би.
    fn with(&self, all: LastSeen) -> Vec<enums::InputPrivacyRule> {
        use enums::InputPrivacyRule as In;
        let matters = |rule: &&In| match rule {
            In::InputPrivacyValueAllowUsers(_)
            | In::InputPrivacyValueAllowChatParticipants(_)
            | In::InputPrivacyValueAllowCloseFriends
            | In::InputPrivacyValueAllowPremium
            | In::InputPrivacyValueAllowBots => all != LastSeen::Everybody,
            _ => all != LastSeen::Nobody,
        };
        let mut rules: Vec<_> = self.exceptions.iter().filter(matters).cloned().collect();
        rules.push(match all {
            LastSeen::Everybody => In::InputPrivacyValueAllowAll,
            LastSeen::Contacts => In::InputPrivacyValueAllowContacts,
            LastSeen::Nobody => In::InputPrivacyValueDisallowAll,
        });
        rules
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use enums::{InputPrivacyRule as In, PrivacyRule as Out};

    fn user(id: i64, access_hash: Option<i64>) -> enums::User {
        types::UserEmpty { id }.into_known(access_hash)
    }

    trait IntoKnown {
        fn into_known(self, access_hash: Option<i64>) -> enums::User;
    }

    impl IntoKnown for types::UserEmpty {
        fn into_known(self, access_hash: Option<i64>) -> enums::User {
            // Два слова прапорців і номер; решти полів немає.
            let mut bytes = 0_u32.to_le_bytes().to_vec();
            bytes.extend(0_u32.to_le_bytes());
            bytes.extend(self.id.to_le_bytes());
            let mut user = types::User::from_bytes(&bytes).unwrap();
            user.access_hash = access_hash;
            user.into()
        }
    }

    fn rules(rules: Vec<Out>, users: Vec<enums::User>) -> Vec<u8> {
        let chats = Vec::new();
        enums::account::PrivacyRules::Rules(types::account::PrivacyRules {
            rules,
            chats,
            users,
        })
        .to_bytes()
    }

    fn only(users: Vec<i64>) -> Out {
        types::PrivacyValueAllowUsers { users }.into()
    }

    fn never(users: Vec<i64>) -> Out {
        types::PrivacyValueDisallowUsers { users }.into()
    }

    fn sent(privacy: &Privacy, step: Step) -> Vec<In> {
        let bytes = privacy.request(step).unwrap();
        let request = functions::account::SetPrivacy::from_bytes(bytes.get(4..).unwrap()).unwrap();
        assert_eq!(request.key, enums::InputPrivacyKey::StatusTimestamp);
        request.rules
    }

    /// Винятки, задані деінде, переживають зміну загального правила — і назад теж.
    #[test]
    fn exceptions_are_kept() {
        let mut privacy = Privacy::default();
        assert!(privacy.request(Step::SetSeen(LastSeen::Nobody)).is_none());
        let known = vec![user(5, Some(55)), user(6, Some(66))];
        let body = rules(
            vec![
                only(vec![5]),
                never(vec![6]),
                Out::PrivacyValueAllowContacts,
            ],
            known,
        );
        assert!(privacy.answered(Step::Seen, &body));
        let person = |user_id, access_hash| {
            vec![
                types::InputUser {
                    user_id,
                    access_hash,
                }
                .into(),
            ]
        };
        let allowed: In = types::InputPrivacyValueAllowUsers {
            users: person(5, 55),
        }
        .into();
        let hidden: In = types::InputPrivacyValueDisallowUsers {
            users: person(6, 66),
        }
        .into();
        let nobody = sent(&privacy, Step::SetSeen(LastSeen::Nobody));
        assert_eq!(nobody, [allowed.clone(), In::InputPrivacyValueDisallowAll]);
        let everybody = sent(&privacy, Step::SetSeen(LastSeen::Everybody));
        assert_eq!(everybody, [hidden.clone(), In::InputPrivacyValueAllowAll]);
        // Сервер відповів лише тим, що ми надіслали.
        let body = rules(
            vec![only(vec![5]), Out::PrivacyValueDisallowAll],
            vec![user(5, Some(55))],
        );
        assert!(privacy.answered(Step::SetSeen(LastSeen::Nobody), &body));
        let contacts = sent(&privacy, Step::SetSeen(LastSeen::Contacts));
        assert_eq!(
            contacts,
            [allowed, hidden, In::InputPrivacyValueAllowContacts]
        );
    }

    /// Людини з винятку не знаємо — не міняємо нічого.
    #[test]
    fn an_exception_is_never_lost_silently() {
        for users in [Vec::new(), vec![user(6, None)]] {
            let mut privacy = Privacy::default();
            let body = rules(vec![never(vec![6]), Out::PrivacyValueAllowAll], users);
            assert!(!privacy.answered(Step::Seen, &body));
            assert!(privacy.request(Step::SetSeen(LastSeen::Contacts)).is_none());
        }
    }

    /// Міняється рівно один прапорець.
    #[test]
    fn other_settings_stay() {
        let mut privacy = Privacy::default();
        assert!(privacy.request(Step::HideRead(true)).is_none());
        let own = types::GlobalPrivacySettings {
            archive_and_mute_new_noncontact_peers: true,
            keep_archived_unmuted: false,
            keep_archived_folders: true,
            hide_read_marks: false,
            new_noncontact_peers_require_premium: false,
            display_gifts_button: true,
            noncontact_peers_paid_stars: Some(7),
            disallowed_gifts: None,
        };
        let body = enums::GlobalPrivacySettings::from(own.clone()).to_bytes();
        assert!(privacy.answered(Step::Settings, &body));
        assert!(privacy.shown().is_none());
        let bytes = privacy.request(Step::HideRead(true)).unwrap();
        let bytes = bytes.get(4..).unwrap();
        let sent = functions::account::SetGlobalPrivacySettings::from_bytes(bytes).unwrap();
        let hidden = types::GlobalPrivacySettings {
            hide_read_marks: true,
            ..own
        };
        assert_eq!(sent.settings, hidden.into());
        let body = rules(vec![Out::PrivacyValueAllowAll, only(vec![])], Vec::new());
        assert!(privacy.answered(Step::Seen, &body));
        let shown = privacy.shown().unwrap();
        assert!(shown.last_seen == LastSeen::Everybody && !shown.exceptions && !shown.hides_read);
    }
}
