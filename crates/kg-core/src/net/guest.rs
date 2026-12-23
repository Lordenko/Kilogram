//! Один акаунт у потоці мережі: вхід чи з'єднання, його файли, прощання з сервером.
//!
//! У кожного своя задача: крок одного — це обмін ключами чи довгий запит, і подія в сусіда не мусить
//! починати його спочатку. Дійшло до кінця — вийшли, прострочено, місце віддали — задача
//! закінчується, і все, що вона тримала, зникає разом із нею.

use std::pin::Pin;

use kg_crypto::wipe_call_stack;
use kg_ipc::{Link, LoginRefusal};
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;

use super::calls::Wire;
use super::files::Files;
use super::login::{self, Input};
use super::online::{self, Online, Works};
use super::{Account, Act, Context, Dc, FAREWELL, News};
use crate::seat::Seat;

/// Що зробити.
pub(super) enum Cue {
    Act(Act),
    /// Профіль знову відкрито, і це акаунт із нього: далі він на цьому місці.
    Unlock(Seat, Box<Account>, Works),
    /// Профіль відкривають: далі він на цьому місці.
    Reseat(Seat),
    /// Профіль закривають. `stays` — лишитись на зв'язку без постійного ключа.
    Close {
        stays: bool,
        ack: oneshot::Sender<Left>,
    },
    /// Серверні дії примусу тимчасовим ключем.
    Farewell {
        log_out: bool,
        end_others: bool,
    },
}

/// Що лишилось після [`Cue::Close`].
#[derive(Default)]
pub(super) struct Left {
    /// Чий це акаунт, якщо він лишився на зв'язку.
    pub(super) who: Option<(Dc, i64)>,
    /// Чи ще прощається з сервером.
    pub(super) parts: bool,
}

type Parting = Pin<Box<dyn Future<Output = ()>>>;

enum Mode {
    Login {
        inputs: mpsc::UnboundedSender<Input>,
        flow: Pin<Box<dyn Future<Output = Online>>>,
    },
    Online(Box<Online>),
    /// Тут більше нікого: задача закінчується.
    Gone,
}

pub(super) struct Guest {
    context: Context,
    cues: mpsc::UnboundedReceiver<Cue>,
    works: Works,
    wire: Wire,
    /// Файли: лише поки профіль відкрито.
    files: Option<Files>,
    mode: Mode,
}

impl Guest {
    /// `why` — чому людину просять увійти знову.
    pub(super) fn log_in(
        context: Context,
        wire: Wire,
        cues: mpsc::UnboundedReceiver<Cue>,
        works: Works,
        why: Option<LoginRefusal>,
    ) -> Self {
        let (inputs, inbox) = mpsc::unbounded_channel();
        let mode = Mode::Login {
            inputs,
            flow: Box::pin(login::run(context.clone(), inbox, why)),
        };
        Self::new(context, wire, cues, works, mode)
    }

    /// Акаунт, який уже записано.
    pub(super) fn open(
        context: Context,
        wire: Wire,
        cues: mpsc::UnboundedReceiver<Cue>,
        works: Works,
        account: Account,
    ) -> Self {
        let mode = Mode::Online(Box::new(Online::new(&context, account, None)));
        Self::new(context, wire, cues, works, mode)
    }

    const fn new(
        context: Context,
        wire: Wire,
        cues: mpsc::UnboundedReceiver<Cue>,
        works: Works,
        mode: Mode,
    ) -> Self {
        Self {
            context,
            cues,
            works,
            wire,
            files: None,
            mode,
        }
    }

    pub(super) async fn run(mut self) {
        loop {
            // Наказ — перший: робота, яку він перервав, або вже непотрібна, або почнеться
            // спочатку.
            let cue = {
                let turn = self
                    .mode
                    .turn(&self.context, &mut self.works, &mut self.wire);
                let files = Files::turn(&mut self.files);
                tokio::select! {
                    biased;
                    cue = self.cues.recv() => Some(cue),
                    () = turn => None,
                    () = files => None,
                }
            };
            match cue {
                None => {}
                Some(Some(cue)) => {
                    if let Some(parting) = self.obey(cue) {
                        parting.await;
                    }
                }
                Some(None) => self.mode = Mode::Gone,
            }
            if matches!(self.mode, Mode::Gone) {
                break;
            }
            // Файли йдуть тим самим ключем, що й повідомлення, і лише поки ті на зв'язку.
            if let (Some(files), Mode::Online(online)) = (&self.files, &self.mode) {
                files.home(online.home());
            }
            // Ключі й пароль проходять через кадри чужих бібліотек (`AUDIT.md` S8).
            wipe_call_stack();
        }
        // Входу, з якого дзвонили, більше немає.
        self.wire.cut_off();
        drop(self);
        wipe_call_stack();
    }

    /// `Some` — лишилось попрощатись, і це кінець.
    fn obey(&mut self, cue: Cue) -> Option<Parting> {
        match cue {
            Cue::Act(act) => self.act(act),
            Cue::Unlock(seat, account, works) => {
                self.context.seat.set(seat);
                self.works = works;
                if let Mode::Online(online) = &mut self.mode {
                    online.unlock(*account);
                }
            }
            Cue::Reseat(seat) => self.context.seat.set(seat),
            Cue::Close { stays, ack } => return self.close(stays, ack),
            Cue::Farewell {
                log_out,
                end_others,
            } => return self.part(log_out, end_others),
        }
        None
    }

    fn act(&mut self, act: Act) {
        match (act, &mut self.mode) {
            (Act::Login(input), Mode::Login { inputs, .. }) => {
                let _ = inputs.send(input);
            }
            // Без запису сесія однаково зникла б із наступним блокуванням, а на сервері лишилась.
            (Act::Saved(done), Mode::Online(online)) => online.saved(done),
            (Act::Follow(from), Mode::Online(online)) => online.follow(*from),
            (Act::Files(pieces, keys), Mode::Online(_)) => {
                self.files = Some(Files::new(&self.context, pieces, keys));
            }
            (Act::LogOut, Mode::Online(online)) => {
                self.files = None;
                online.log_out();
            }
            (Act::Devices(ask), Mode::Online(online)) => online.ask_devices(ask),
            (Act::Privacy(ask), Mode::Online(online)) => online.ask_privacy(ask),
            (Act::Letters(place), Mode::Online(online)) => online.mind_letters(place),
            (Act::Kept, Mode::Online(online)) => online.kept(),
            _ => {}
        }
    }

    /// Відповідає, коли забуто вже все, що мусить: доти блокування не скінчилось.
    fn close(&mut self, stays: bool, ack: oneshot::Sender<Left>) -> Option<Parting> {
        self.files = None;
        // У роботах — текст повідомлень: заблоковане ядро тримати його не мусить.
        while self.works.try_recv().is_ok() {}
        let mut parting = None;
        let mut who = None;
        match &mut self.mode {
            // Вихід, якого людина вже попросила, доробить тимчасовий ключ: інакше сесія лишилась би
            // на сервері. Так само — вхід, якого не записано.
            Mode::Online(online) if online.is_leaving() || !online.is_saved() => {
                parting = self.part(true, false);
            }
            Mode::Online(online) if stays => who = online.hold().then(|| online.who()),
            _ => {}
        }
        if who.is_none() {
            self.mode = Mode::Gone;
        }
        let parts = parting.is_some();
        wipe_call_stack();
        let _ = ack.send(Left { who, parts });
        parting
    }

    /// Серверні дії наостанок, скільки встигнемо, і кінець. Постійний ключ стирається вже тут.
    fn part(&mut self, log_out: bool, end_others: bool) -> Option<Parting> {
        self.files = None;
        let Mode::Online(mut online) = std::mem::replace(&mut self.mode, Mode::Gone) else {
            return None;
        };
        online.forget();
        self.wire.cut_off();
        Some(Box::pin(async move {
            let _ = timeout(FAREWELL, online.leave(log_out, end_others)).await;
        }))
    }
}

impl Mode {
    /// Робить своє, доки не зміниться режим чи не станеться подія. Обірвати можна будь-де.
    async fn turn(&mut self, context: &Context, works: &mut Works, wire: &mut Wire) {
        match self {
            Self::Gone => {}
            Self::Login { flow, .. } => {
                let online = flow.as_mut().await;
                if let Some(account) = online.account() {
                    context.tell(News::LoggedIn(account));
                }
                *self = Self::Online(Box::new(online));
            }
            Self::Online(online) => match online.turn(works, wire).await {
                online::Turn::On => {}
                online::Turn::Expired => {
                    *self = Self::Gone;
                    context.tell(News::Expired);
                }
                online::Turn::LoggedOut(why) => {
                    *self = Self::Gone;
                    context.tell(News::Link(Link::Off));
                    context.tell(News::LoggedOut(why));
                }
                online::Turn::Stayed => context.tell(News::Refused {
                    why: LoginRefusal::Offline,
                    wait: 0,
                }),
            },
        }
        // Ключі й пароль щойно могли пройти через кадри чужих бібліотек.
        wipe_call_stack();
    }
}
