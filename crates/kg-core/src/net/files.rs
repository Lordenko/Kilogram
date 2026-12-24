//! Шматки файлів: завантаження й вивантаження. Окремі з'єднання, щоб великий файл не тримав
//! повідомлень, і окреме майбутнє потоку мережі: блокування кидає його цілим — із чергою,
//! з'єднаннями й постійними ключами чужих датацентрів.
//!
//! Файл лежить у датацентрі, куди його надіслали. Наш — той самий тимчасовий ключ, що й у
//! повідомлень. Для чужого треба свій постійний ключ: сервер переносить на нього вхід
//! (`auth.exportAuthorization`), а ми зберігаємо його в профілі, щоб не робити цього щоразу.

use std::collections::BTreeMap;
use std::pin::Pin;
use std::time::Duration;

use grammers_crypto::AuthKey;
use grammers_mtsender::RpcError;
use grammers_tl_types::{RemoteCall, enums, functions, types};
use kg_crypto::wipe_call_stack;
use kg_ipc::{FileTrouble, PART_MAX};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

use super::keys::{Temporary, server_now};
use super::link::{CallError, Link, permanent_key};
use super::remote::Remote;
use super::{Context, Dc, News};

/// З'єднання, яким довго не користувались, закриваємо: сервер зробив би це сам.
const IDLE: Duration = Duration::from_secs(60);
/// Пауза після обриву.
const TROUBLE: Duration = Duration::from_secs(2);

/// Де взяти файл.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Spot {
    /// Повідомлення з ним: посилання на файл старіє, а свіже є лише в самому повідомленні.
    pub(crate) id: i32,
    /// Канал і право звертатись до нього; `None` — решта чатів, у них нумерація спільна.
    pub(crate) channel: Option<(i64, i64)>,
    /// `None` — ще не відомо: одноразове в базу не пишеться.
    pub(crate) remote: Option<Remote>,
}

/// Файл, який вивантажуємо.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Uploaded {
    /// Число, яке ми йому дали.
    pub(crate) file: i64,
    pub(crate) parts: i32,
    /// Понад 10 МБ: сервер бере такі іншим запитом.
    pub(crate) big: bool,
    /// Число, під яким сервер має обкладинку цього відео.
    pub(crate) thumb: Option<i64>,
}

/// Один шматок. Відповідь — [`News::Passed`] із тим самим номером роботи.
pub(crate) enum Piece {
    Get {
        job: u32,
        spot: Box<Spot>,
        from: u64,
    },
    Put {
        job: u32,
        upload: Uploaded,
        part: i32,
        bytes: Vec<u8>,
    },
}

/// Що вийшло.
pub(crate) enum Passed {
    Got {
        bytes: Vec<u8>,
        /// Свіже місце файла, якщо старе не діяло.
        fresh: Option<Box<Remote>>,
        /// Одноразове: скільки секунд показувати.
        seconds: u32,
    },
    Taken,
    /// Зв'язку немає чи сервер просить зачекати: спитати знову.
    Later(Duration),
    Failed(FileTrouble),
}

/// Чим говорити з домашнім датацентром.
#[derive(Clone)]
pub(super) struct Home {
    pub(super) dc: Dc,
    pub(super) key: Temporary,
    pub(super) offset: i32,
}

impl Home {
    fn is(&self, other: &Self) -> bool {
        (self.dc, self.key.key.key_id()) == (other.dc, other.key.key.key_id())
    }
}

/// Робота, що триває, доки профіль відкрито.
pub(super) struct Files {
    run: Pin<Box<dyn Future<Output = ()>>>,
    home: watch::Sender<Option<Home>>,
}

impl Files {
    /// `keys` — постійні ключі чужих датацентрів, які вже знає профіль.
    pub(super) fn new(
        context: &Context,
        pieces: mpsc::UnboundedReceiver<Piece>,
        keys: Vec<(i32, AuthKey)>,
    ) -> Self {
        let (home, watched) = watch::channel(None);
        let runner = Runner {
            context: context.clone(),
            home: watched,
            foreign: keys.into_iter().collect(),
            lines: BTreeMap::new(),
        };
        Self {
            run: Box::pin(runner.run(pieces)),
            home,
        }
    }

    /// Ключ повідомлень; `None` — зв'язку немає.
    pub(super) fn home(&self, home: Option<Home>) {
        self.home.send_if_modified(|old| {
            let same = match (&*old, &home) {
                (Some(old), Some(new)) => old.is(new),
                (None, None) => true,
                _ => false,
            };
            *old = home;
            !same
        });
    }

    pub(super) async fn turn(files: &mut Option<Self>) {
        match files {
            Some(files) => files.run.as_mut().await,
            None => std::future::pending().await,
        }
        *files = None;
    }
}

/// З'єднання з одним датацентром.
struct Line {
    link: Link,
    key: Temporary,
    used: Instant,
}

struct Runner {
    context: Context,
    home: watch::Receiver<Option<Home>>,
    /// Постійні ключі чужих датацентрів.
    foreign: BTreeMap<i32, AuthKey>,
    lines: BTreeMap<i32, Line>,
}

/// Чому шматка немає.
enum Stop {
    Call(CallError),
    Trouble(FileTrouble),
}

impl From<CallError> for Stop {
    fn from(error: CallError) -> Self {
        Self::Call(error)
    }
}

/// Найдовше чекати один шматок не можна: `FILE_MIGRATE` і застарілі посилання — по разу.
const ROUNDS: u32 = 4;

impl Runner {
    async fn run(mut self, mut pieces: mpsc::UnboundedReceiver<Piece>) {
        loop {
            let piece = tokio::select! {
                piece = pieces.recv() => piece,
                () = tokio::time::sleep(IDLE), if !self.lines.is_empty() => {
                    self.lines.retain(|_, line| line.used.elapsed() < IDLE);
                    continue;
                }
            };
            let Some(piece) = piece else {
                return;
            };
            let (job, done) = match piece {
                Piece::Get { job, spot, from } => (job, self.get(*spot, from).await),
                Piece::Put {
                    job,
                    upload,
                    part,
                    bytes,
                } => {
                    let done = self.put(upload, part, bytes).await;
                    (job, done.map(|()| Passed::Taken))
                }
            };
            let passed = done.unwrap_or_else(|stop| match stop {
                Stop::Trouble(why) => Passed::Failed(why),
                Stop::Call(error) => refusal(&error),
            });
            wipe_call_stack();
            self.context.tell(News::Passed(job, passed));
        }
    }

    async fn put(&mut self, upload: Uploaded, part: i32, bytes: Vec<u8>) -> Result<(), Stop> {
        let home = self.home().await;
        let Uploaded {
            file, parts, big, ..
        } = upload;
        let taken = if big {
            let request = functions::upload::SaveBigFilePart {
                file_id: file,
                file_part: part,
                file_total_parts: parts,
                bytes,
            };
            self.call(&home, home.dc.id, &request).await?
        } else {
            let request = functions::upload::SaveFilePart {
                file_id: file,
                file_part: part,
                bytes,
            };
            self.call(&home, home.dc.id, &request).await?
        };
        if taken {
            Ok(())
        } else {
            Err(Stop::Trouble(FileTrouble::Failed))
        }
    }

    async fn get(&mut self, mut spot: Spot, from: u64) -> Result<Passed, Stop> {
        let home = self.home().await;
        let (mut fresh, mut seconds) = (None, 0);
        let cover = spot.remote.as_ref().is_some_and(Remote::is_cover);
        for _ in 0..ROUNDS {
            let remote = match spot.remote.take() {
                Some(remote) => remote,
                None => {
                    let (remote, shown) = self.look_up(&home, &spot).await?;
                    seconds = shown;
                    let gone = Stop::Trouble(FileTrouble::Gone);
                    let remote = if cover {
                        remote.cover().ok_or(gone)?
                    } else {
                        remote
                    };
                    fresh = Some(remote.clone());
                    remote
                }
            };
            let request = functions::upload::GetFile {
                precise: false,
                cdn_supported: false,
                location: remote.location(),
                offset: i64::try_from(from).unwrap_or(i64::MAX),
                limit: i32::try_from(PART_MAX).unwrap_or(i32::MAX),
            };
            let error = match self.call(&home, remote.dc, &request).await {
                Ok(enums::upload::File::File(file)) => {
                    let fresh = fresh.map(Box::new);
                    let bytes = file.bytes;
                    return Ok(Passed::Got {
                        bytes,
                        fresh,
                        seconds,
                    });
                }
                // Ми сказали, що чужих серверів із копіями не вміємо.
                Ok(enums::upload::File::CdnRedirect(_)) => {
                    return Err(Stop::Trouble(FileTrouble::Failed));
                }
                Err(Stop::Call(CallError::Rpc(error))) => error,
                Err(stop) => return Err(stop),
            };
            if let Some(dc) = moved(&error) {
                let mut remote = remote;
                remote.dc = dc;
                fresh = Some(remote.clone());
                spot.remote = Some(remote);
            } else if remote.is_secret() || !error.name.starts_with("FILE_REFERENCE_") {
                // Номера повідомлення секретного чату сервер не знає: під ним лежало б чуже.
                return Err(CallError::Rpc(error).into());
            }
        }
        Err(Stop::Trouble(FileTrouble::Failed))
    }

    /// Питає саме повідомлення: у ньому свіже посилання на файл.
    async fn look_up(&mut self, home: &Home, spot: &Spot) -> Result<(Remote, u32), Stop> {
        let id = vec![types::InputMessageId { id: spot.id }.into()];
        let messages = match spot.channel {
            Some((channel_id, access_hash)) => {
                let channel = types::InputChannel {
                    channel_id,
                    access_hash,
                };
                let request = functions::channels::GetMessages {
                    channel: channel.into(),
                    id,
                };
                self.call(home, home.dc.id, &quietly(request)).await?
            }
            None => {
                let request = functions::messages::GetMessages { id };
                self.call(home, home.dc.id, &quietly(request)).await?
            }
        };
        let gone = Stop::Trouble(FileTrouble::Gone);
        let messages = match messages {
            enums::messages::Messages::Messages(m) => m.messages,
            enums::messages::Messages::Slice(m) => m.messages,
            enums::messages::Messages::ChannelMessages(m) => m.messages,
            enums::messages::Messages::NotModified(_) => return Err(gone),
        };
        let media = messages.into_iter().find_map(|message| match message {
            enums::Message::Message(m) if m.id == spot.id => m.media,
            _ => None,
        });
        let media = media.ok_or(gone)?;
        let seconds = match &media {
            enums::MessageMedia::Photo(p) => p.ttl_seconds.map(seconds),
            enums::MessageMedia::Document(d) => d.ttl_seconds.map(seconds),
            _ => None,
        };
        let remote = Remote::of(&media).ok_or(Stop::Trouble(FileTrouble::Gone))?;
        Ok((remote, seconds.unwrap_or(0)))
    }

    /// Чекає, доки повідомлення буде чим передавати.
    async fn home(&mut self) -> Home {
        loop {
            if let Some(home) = self.home.borrow_and_update().clone() {
                return home;
            }
            if self.home.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
    }

    /// Запит до датацентру `dc`. З'єднання, що зламалось, наступний запит відкриє знову.
    async fn call<R: RemoteCall>(
        &mut self,
        home: &Home,
        dc: i32,
        request: &R,
    ) -> Result<R::Return, Stop> {
        let mut line = match self.lines.remove(&dc) {
            // Домашній ключ міг змінитись: старий скоро забуде сервер.
            Some(line) if dc != home.dc.id || same(&line, home) => line,
            _ => self.open(home, dc).await?,
        };
        // Оновлення йдуть з'єднанням повідомлень, а не цим: файлові запити сервер і так рахує
        // такими, решту загортаємо.
        let answer = line.link.call(request).await;
        line.link.take_updates();
        line.used = Instant::now();
        match answer {
            Ok(answer) => {
                self.lines.insert(dc, line);
                Ok(answer)
            }
            Err(CallError::Rpc(error)) => {
                let error = CallError::Rpc(error);
                if dc != home.dc.id && error.is_logged_out() {
                    // Вхід у чужому датацентрі скінчився: домашній дасть новий.
                    self.foreign.remove(&dc);
                    return Err(CallError::Lost.into());
                }
                self.lines.insert(dc, line);
                Err(error.into())
            }
            Err(error) => Err(error.into()),
        }
    }

    async fn open(&mut self, home: &Home, dc: i32) -> Result<Line, Stop> {
        let api = self.context.api.ok_or(CallError::Lost)?;
        if dc == home.dc.id {
            let key = home.key.clone();
            let mut link =
                Link::with_key(home.dc, &key.key, key.salt, home.offset, &self.context).await?;
            let hello = quietly(functions::help::GetNearestDc {});
            link.greet(api, hello).await?;
            return Ok(Line::new(link, key));
        }
        let place = Dc::known(dc, home.dc.test).ok_or(Stop::Trouble(FileTrouble::Failed))?;
        if let Some(permanent) = self.foreign.get(&dc).cloned() {
            let hello = quietly(functions::help::GetNearestDc {});
            match self.greet(place, &permanent, hello).await {
                Ok(line) => return Ok(line),
                // Забув сервер ключ чи вхід на ньому — той самий ключ дістав би ту саму відмову
                // щоразу, і після перезапуску теж (`AUDIT.md` C12). Домашній дасть новий вхід.
                Err(error) if unwelcome(&error) => drop(self.foreign.remove(&dc)),
                Err(error) => return Err(error.into()),
            }
        }
        let export = quietly(functions::auth::ExportAuthorization { dc_id: dc });
        let exported = Box::pin(self.call(home, home.dc.id, &export)).await?;
        let enums::auth::ExportedAuthorization::Authorization(exported) = exported;
        let permanent = permanent_key(place, &self.context).await?;
        let import = quietly(functions::auth::ImportAuthorization {
            id: exported.id,
            bytes: exported.bytes,
        });
        let line = self.greet(place, &permanent, import).await?;
        self.foreign.insert(dc, permanent.clone());
        self.context.tell(News::Line(dc, permanent));
        Ok(line)
    }

    /// З'єднання з чужим датацентром: `permanent` — його ключ, `hello` — перший запит.
    async fn greet<R: RemoteCall>(
        &self,
        place: Dc,
        permanent: &AuthKey,
        hello: R,
    ) -> Result<Line, CallError> {
        let api = self.context.api.ok_or(CallError::Lost)?;
        let (mut link, key) = Link::with_new_key(place, permanent, &self.context).await?;
        link.greet(api, hello).await?;
        Ok(Line::new(link, key))
    }
}

impl Line {
    fn new(link: Link, key: Temporary) -> Self {
        let used = Instant::now();
        Self { link, key, used }
    }
}

fn same(line: &Line, home: &Home) -> bool {
    line.key.key.key_id() == home.key.key.key_id() && line.key.ends > server_now(line.link.offset())
}

fn quietly<R>(query: R) -> functions::InvokeWithoutUpdates<R> {
    functions::InvokeWithoutUpdates { query }
}

/// Чи відмовив чужий датацентр саме нашому ключу, а не попросив зачекати.
fn unwelcome(error: &CallError) -> bool {
    match error {
        CallError::NoKey => true,
        CallError::Rpc(e) => (400..500).contains(&e.code) && error.flood().is_none(),
        CallError::Unreachable | CallError::Lost => false,
    }
}

/// `FILE_MIGRATE_X`: файл в іншому датацентрі.
fn moved(error: &RpcError) -> Option<i32> {
    let dc = error.value.filter(|_| error.name == "FILE_MIGRATE")?;
    i32::try_from(dc).ok()
}

/// Одноразове на стільки секунд; найбільше число — «доки не закриють».
fn seconds(ttl: i32) -> u32 {
    let ttl = u32::try_from(ttl).ok();
    ttl.filter(|ttl| (1..0x7fff_ffff).contains(ttl))
        .unwrap_or(u32::MAX)
}

fn refusal(error: &CallError) -> Passed {
    if let Some(wait) = error.flood() {
        return Passed::Later(wait);
    }
    match error {
        // Свої внутрішні тайм-аути сервер каже від'ємним кодом.
        CallError::Rpc(e) if (400..500).contains(&e.code) && !error.is_logged_out() => {
            Passed::Failed(match e.name.as_str() {
                "FILE_ID_INVALID" | "LOCATION_INVALID" | "CHANNEL_PRIVATE" => FileTrouble::Gone,
                _ => FileTrouble::Failed,
            })
        }
        _ => Passed::Later(TROUBLE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(code: i32, name: &str, value: Option<u32>) -> RpcError {
        RpcError {
            code,
            name: name.into(),
            value,
            caused_by: None,
        }
    }

    #[test]
    fn the_server_says_when_and_where_to_ask() {
        assert_eq!(moved(&error(303, "FILE_MIGRATE", Some(2))), Some(2));
        assert_eq!(moved(&error(303, "USER_MIGRATE", Some(2))), None);
        let said = |code, name, value| refusal(&CallError::Rpc(error(code, name, value)));
        let premium = said(420, "FLOOD_PREMIUM_WAIT", Some(7));
        assert!(matches!(premium, Passed::Later(pause) if pause == Duration::from_secs(7)));
        assert!(matches!(said(-503, "Timeout", None), Passed::Later(_)));
        assert!(matches!(
            said(400, "LOCATION_INVALID", None),
            Passed::Failed(FileTrouble::Gone)
        ));
        assert!(matches!(refusal(&CallError::Lost), Passed::Later(_)));
        // Вхід закінчився: про це дізнається з'єднання повідомлень, а файл зачекає.
        assert!(matches!(
            said(401, "AUTH_KEY_UNREGISTERED", None),
            Passed::Later(_)
        ));
    }

    #[test]
    fn a_refused_key_is_told_apart_from_a_wait() {
        let said = |code, name, value| unwelcome(&CallError::Rpc(error(code, name, value)));
        assert!(said(401, "AUTH_KEY_UNREGISTERED", None));
        assert!(said(400, "ENCRYPTED_MESSAGE_INVALID", None));
        assert!(unwelcome(&CallError::NoKey));
        assert!(!said(420, "FLOOD_WAIT", Some(7)));
        assert!(!said(-503, "Timeout", None));
        assert!(!unwelcome(&CallError::Lost));
    }

    #[test]
    fn one_time_photos_are_timed() {
        assert_eq!(seconds(30), 30);
        for ttl in [i32::MAX, 0, -1] {
            assert_eq!(seconds(ttl), u32::MAX);
        }
    }
}
