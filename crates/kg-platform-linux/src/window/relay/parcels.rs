//! Перетягнуте на вікно й скопійована картинка: їх бере ядро, а не UI-процес (`ARCHITECTURE.md`
//! §1.19, `AUDIT.md` S240).
//!
//! Перетягують шляхи до файлів людини. Дізнавшись їх від UI, ядро надсилало б усе, що назве
//! зламаний UI, тож про перетягування він не чує взагалі: шлях іде каналом від чужої програми
//! просто в ядро. Свого перетягування UI теж не починає — кинув би собі ж що завгодно.
//!
//! Композитор спершу називає нову пропозицію і її види, а що це — буфер обміну чи перетягуване, —
//! аж наступною подією. Доти вона наша; буфер після цього дістається клієнтові, як і раніше.

use std::os::fd::OwnedFd;

use super::super::wire::{Broken, string, text, word, words};
use super::{Owner, Relay, op, t};

/// Перетягують файли.
const FILES: &str = "text/uri-list";
/// Картинки, які розбирає `kg-media`, від кращої.
const PICTURES: [&str; 2] = ["image/png", "image/jpeg"];
/// `wl_data_device_manager.dnd_action.copy`: файл людини лишається, де лежав.
const COPY: u32 = 1;
/// Скільки пропозицій чекати, чим вони є, і скільки видів пам'ятати про кожну.
const PARCELS_MAX: usize = 8;
const KINDS_MAX: usize = 256;

/// Що сталося з перетягуваним.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Drag {
    /// Файли над вікном.
    Over,
    /// Їх понесли далі.
    Away,
    /// Відпустили тут: чекає на [`Relay::take_drop`].
    Dropped,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Чим є, ще не сказано.
    New,
    Over,
    Dropped,
}

/// Пропозиція, про яку клієнт не знає.
struct Parcel {
    offer: u32,
    /// `wl_data_device`, до якого вона прийшла.
    device: u32,
    version: u32,
    /// Тіла подій `offer` і `source_actions`: клієнтові їх треба повторити.
    kinds: Vec<Vec<u8>>,
    actions: Option<Vec<u8>>,
    stage: Stage,
    /// Композитор погодився на копію: без цього «готово» — помилка протоколу.
    agreed: bool,
}

impl Parcel {
    fn has(&self, kind: &str) -> bool {
        let same = |body: &Vec<u8>| text(body, 0) == Ok(kind.as_bytes());
        self.kinds.iter().any(same)
    }
}

#[derive(Default)]
pub(super) struct Parcels {
    all: Vec<Parcel>,
    /// Скопійована картинка: номер пропозиції в буфері обміну і її вид.
    copied: Option<(u32, &'static str)>,
    news: Vec<Drag>,
}

impl Relay {
    /// Подія `wl_data_device`. `true` — клієнтові її не переказувати.
    pub(super) fn handed(
        &mut self,
        device: u32,
        version: u32,
        opcode: u16,
        body: &[u8],
    ) -> Result<bool, Broken> {
        match opcode {
            op::data_device::DATA_OFFER => {
                let offer = word(body, 0)?;
                let upper = self.birth(&t::WL_DATA_OFFER, version, Owner::Keeper);
                if offer < super::SERVER || self.given.len() >= super::OBJECTS_MAX {
                    return Err(Broken);
                }
                // Номер попередньої, з якою вже попрощались.
                self.parcels.all.retain(|parcel| parcel.offer != offer);
                self.parcels.copied.take_if(|(copied, _)| *copied == offer);
                self.given.insert(offer, upper);
                while self.parcels.all.len() >= PARCELS_MAX {
                    let old = self.parcels.all.remove(0);
                    self.part_with(old.offer)?;
                }
                self.parcels.all.push(Parcel {
                    offer,
                    device,
                    version,
                    kinds: Vec::new(),
                    actions: None,
                    stage: Stage::New,
                    agreed: false,
                });
                Ok(true)
            }
            op::data_device::ENTER => {
                self.hover(word(body, 0)?, word(body, 16)?)?;
                Ok(true)
            }
            op::data_device::MOTION => Ok(true),
            op::data_device::LEAVE => {
                self.drop_parcels(|parcel| parcel.device == device && parcel.stage == Stage::Over)?;
                Ok(true)
            }
            op::data_device::DROP => {
                let mut over = self.parcels.all.iter_mut();
                let over = over.find(|p| p.device == device && p.stage == Stage::Over);
                if let Some(parcel) = over {
                    parcel.stage = Stage::Dropped;
                    self.parcels.news.push(Drag::Dropped);
                }
                Ok(true)
            }
            op::data_device::SELECTION => {
                self.introduce(device, word(body, 0)?)?;
                Ok(false)
            }
            _ => Err(Broken),
        }
    }

    /// Подія пропозиції, про яку клієнт ще не знає.
    pub(super) fn described(&mut self, offer: u32, opcode: u16, body: &[u8]) -> Result<(), Broken> {
        let mut known = self.parcels.all.iter_mut();
        let Some(parcel) = known.find(|parcel| parcel.offer == offer) else {
            return Ok(());
        };
        match opcode {
            op::data_offer::OFFER if parcel.kinds.len() < KINDS_MAX => {
                parcel.kinds.push(body.to_vec());
            }
            op::data_offer::SOURCE_ACTIONS => parcel.actions = Some(body.to_vec()),
            op::data_offer::ACTION => parcel.agreed = word(body, 0)? == COPY,
            _ => {}
        }
        Ok(())
    }

    /// Пропозиція виявилась буфером обміну: клієнт дізнається про неї зараз, ніби щойно.
    fn introduce(&mut self, device: u32, offer: u32) -> Result<(), Broken> {
        self.parcels.copied = None;
        let at = self.parcels.all.iter().position(|p| p.offer == offer);
        let Some(at) = at else {
            return Ok(());
        };
        let parcel = self.parcels.all.remove(at);
        let picture = PICTURES.into_iter().find(|kind| parcel.has(kind));
        let lower = self.lend(&t::WL_DATA_OFFER, parcel.version, offer)?;
        let Some(Owner::Client(to)) = self.upper(device).map(|upper| upper.owner) else {
            return Err(Broken);
        };
        if let Some(upper) = self.upper_mut(offer) {
            upper.owner = Owner::Client(lower);
        }
        let said = words(&[lower]);
        self.to_client
            .say(to, op::data_device::DATA_OFFER, said, None)?;
        for kind in parcel.kinds {
            self.to_client
                .say(lower, op::data_offer::OFFER, kind, None)?;
        }
        if let Some(actions) = parcel.actions {
            self.to_client
                .say(lower, op::data_offer::SOURCE_ACTIONS, actions, None)?;
        }
        self.parcels.copied = picture.map(|kind| (offer, kind));
        Ok(())
    }

    /// Щось принесли до вікна. Файли — беремо, решті відмовляємо: курсор це й покаже.
    fn hover(&mut self, serial: u32, offer: u32) -> Result<(), Broken> {
        let mut known = self.parcels.all.iter_mut();
        let Some(parcel) = known.find(|parcel| parcel.offer == offer) else {
            return Ok(());
        };
        parcel.stage = Stage::Over;
        let (version, files) = (parcel.version, parcel.has(FILES));
        let mut body = words(&[serial]);
        body.extend(if files { string(FILES)? } else { words(&[0]) });
        self.to_server
            .say(offer, op::data_offer::ACCEPT, body, None)?;
        if version >= 3 {
            let actions = if files { [COPY, COPY] } else { [0, 0] };
            self.ask(offer, op::data_offer::SET_ACTIONS, &actions)?;
        }
        if files {
            self.parcels.news.push(Drag::Over);
        } else {
            // Далі це нас не стосується: ні «над вікном», ні «відпустили».
            self.parcels.all.retain(|parcel| parcel.offer != offer);
            self.part_with(offer)?;
        }
        Ok(())
    }

    fn drop_parcels(&mut self, which: impl Fn(&Parcel) -> bool) -> Result<(), Broken> {
        let gone: Vec<Parcel> = self.parcels.all.extract_if(.., |p| which(p)).collect();
        for parcel in gone {
            if parcel.stage == Stage::Over {
                self.parcels.news.push(Drag::Away);
            }
            self.part_with(parcel.offer)?;
        }
        Ok(())
    }

    /// Клієнта більше немає — і всього, що несли до нього.
    pub(super) fn forget_parcels(&mut self) -> Result<(), Broken> {
        self.parcels.copied = None;
        self.drop_parcels(|_| true)
    }

    /// `wl_data_device` більше немає.
    pub(super) fn forget_device(&mut self, device: u32) -> Result<(), Broken> {
        self.drop_parcels(|parcel| parcel.device == device)
    }

    pub(super) const fn has_parcels(&self) -> bool {
        !self.parcels.all.is_empty() || self.parcels.copied.is_some()
    }

    /// Що сталося з перетягуваним відтоді, як питали востаннє.
    pub(crate) fn take_drags(&mut self) -> Vec<Drag> {
        std::mem::take(&mut self.parcels.news)
    }

    /// Шляхи відпущених файлів — у цей канал. Немає нічого — канал закриється порожнім.
    pub(crate) fn take_drop(&mut self, to: OwnedFd) -> Result<(), Broken> {
        let mut all = self.parcels.all.iter();
        match all.find(|parcel| parcel.stage == Stage::Dropped) {
            Some(parcel) => self.receive(parcel.offer, FILES, to),
            None => Ok(()),
        }
    }

    /// Відпущене взято чи непотрібне: чужа програма може про нього забути.
    pub(crate) fn end_drop(&mut self) -> Result<(), Broken> {
        let dropped = |parcel: &Parcel| parcel.stage == Stage::Dropped;
        let all = self.parcels.all.iter();
        let done: Vec<u32> = all
            .filter(|p| dropped(p) && p.agreed && p.version >= 3)
            .map(|p| p.offer)
            .collect();
        for offer in done {
            self.ask(offer, op::data_offer::FINISH, &[])?;
        }
        self.drop_parcels(dropped)
    }

    /// Скопійована картинка — у цей канал; немає її — канал закриється порожнім.
    pub(crate) fn paste(&mut self, to: OwnedFd) -> Result<(), Broken> {
        let alive = |offer| {
            let upper = self.upper(offer);
            upper.is_some_and(|upper| upper.alive && upper.interface.is(&t::WL_DATA_OFFER))
        };
        match self.parcels.copied.filter(|(offer, _)| alive(*offer)) {
            Some((offer, kind)) => self.receive(offer, kind, to),
            None => Ok(()),
        }
    }

    fn receive(&mut self, offer: u32, kind: &str, to: OwnedFd) -> Result<(), Broken> {
        let body = string(kind)?;
        self.to_server
            .say(offer, op::data_offer::RECEIVE, body, Some(to))
    }
}
