//! Вхід у Telegram: номер і код, QR-код, хмарний пароль (<https://core.telegram.org/api/auth>).
//!
//! Кроки не знають, звідки беруться відповіді: [`Gate`] у роботі — з'єднання, у тестах — сценарій.

use std::pin::pin;
use std::time::Duration;

use grammers_crypto::{AuthKey, dh, two_factor_auth};
use grammers_session::updates::UpdatesLike;
use grammers_tl_types::{Deserializable, RemoteCall, Serializable, enums, functions, types};
use kg_crypto::{Entropy, OsEntropy, wipe_call_stack};
use kg_ipc::{CodeVia, Link as State, LoginRefusal, LoginStep, SHOWN_TEXT_MAX};
use kg_secmem::{Arena, SecretBuf};
use qrcodegen::{QrCode, QrCodeEcc, QrSegment, Version};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::sleep;

use super::keys::{Temporary, server_now};
use super::link::{CallError, Link, permanent_key};
use super::online::Online;
use super::{Account, Api, Context, Dc, News};

/// Датацентр, з якого починаємо: чий номер — скаже сервер.
const FIRST_DC: i32 = 2;
/// Пауза, коли немає зв'язку.
const PAUSE: Duration = Duration::from_secs(5);
/// Найбільша версія QR-коду: сторона — `kg_ipc::QR_SIDE_MAX`.
const QR_VERSION_MAX: u8 = 10;

/// Що ввела людина.
pub(crate) enum Input {
    Phone(String),
    Qr,
    Code(String),
    Password(SecretBuf),
    Resend,
    Back,
}

/// Датацентр, з яким говорить вхід.
trait Gate {
    /// `again` — чи можна надіслати ще раз, коли невідомо, чи дійшло.
    async fn call(&mut self, body: Vec<u8>, again: bool) -> Result<Vec<u8>, CallError>;
    /// Доробити, поки людина думає: чекати на це вона не мусить.
    fn later(&mut self, chore: Chore);
    /// Далі — інший датацентр. `false` — такого немає.
    fn go_to(&mut self, dc: i32) -> bool;
    /// Тримає з'єднання; повертається, коли хтось відсканував QR-код. Обірвати можна будь-де.
    async fn scanned(&mut self);
    /// Час сервера.
    fn now(&self) -> i32;
}

/// Що лишається зробити на сервері, коли людина передумала.
enum Chore {
    /// Код уже не потрібен.
    Cancel(functions::auth::CancelCode),
    /// Запит кинули на півдорозі, і сервер, можливо, вже впустив нас: вийти й забути цей ключ.
    LogOut,
}

/// Запит, який не шкодить і вдруге.
async fn ask<R: RemoteCall>(gate: &mut impl Gate, request: &R) -> Result<R::Return, CallError> {
    let body = gate.call(request.to_bytes(), true).await?;
    R::Return::from_bytes(&body).map_err(|_| CallError::Lost)
}

/// Запит, який удруге означав би інше: використаний код — уже недійсний.
async fn once<R: RemoteCall>(gate: &mut impl Gate, request: &R) -> Result<R::Return, CallError> {
    let body = gate.call(request.to_bytes(), false).await?;
    R::Return::from_bytes(&body).map_err(|_| CallError::Lost)
}

/// Хто ми для сервера: відповідь на вхід загубилась, але він міг нас і впустити.
async fn who(gate: &mut impl Gate) -> Result<Result<User, Stop>, CallError> {
    let request = functions::users::GetUsers {
        id: vec![enums::InputUser::UserSelf],
    };
    let user = ask(gate, &request).await?.pop();
    Ok(user.map_or(Err(Stop::Refused(LoginRefusal::Failed, 0)), known))
}

/// Вхід кодом чи паролем. `doubt` — минула відповідь загубилась, і чи ввійшли ми, невідомо;
/// `outside` впізнає відповідь того, хто не ввійшов.
async fn enter<R: RemoteCall<Return = enums::auth::Authorization>>(
    gate: &mut impl Gate,
    request: &R,
    doubt: &mut bool,
    outside: impl Fn(&CallError) -> bool,
) -> Result<Result<User, Stop>, CallError> {
    let mut tried = false;
    loop {
        if *doubt {
            match who(gate).await {
                Err(error) if outside(&error) => *doubt = false,
                answer => return answer,
            }
            if tried {
                return Err(CallError::Lost);
            }
        }
        tried = true;
        match once(gate, request).await {
            Err(CallError::Lost) => *doubt = true,
            answer => return answer.map(entered),
        }
    }
}

/// Проводить через вхід, хоч скільки спроб це займе. `why` — чому доводиться входити знову.
pub(super) async fn run(
    context: Context,
    inputs: UnboundedReceiver<Input>,
    why: Option<LoginRefusal>,
) -> Online {
    let mut lobby = Lobby {
        dc: Dc {
            id: FIRST_DC,
            test: context.test,
        },
        context: context.clone(),
        keys: Vec::new(),
        link: None,
        chores: Vec::new(),
    };
    let mut desk = Desk { context, inputs };
    let mut refused = why.map(|why| (why, 0));
    loop {
        let user = log_in(&mut lobby, &mut desk, refused).await;
        if let Some(online) = lobby.enter(user) {
            return online;
        }
        // Не буває: вхід щойно відповів цим з'єднанням.
        refused = Some((LoginRefusal::Failed, 0));
    }
}

struct User {
    id: i64,
    name: String,
    premium: bool,
}

/// Чому спроба закінчилась нічим.
enum Stop {
    Back,
    /// «Назад» посеред запиту чи після прийнятого коду.
    Abandoned,
    Refused(LoginRefusal, u32),
}

impl From<CallError> for Stop {
    fn from(error: CallError) -> Self {
        let (why, wait) = refusal(&error);
        Self::Refused(why, wait)
    }
}

fn refusal(error: &CallError) -> (LoginRefusal, u32) {
    let CallError::Rpc(error) = error else {
        return (LoginRefusal::Offline, 0);
    };
    let why = match error.name.as_str() {
        "PHONE_NUMBER_INVALID" => LoginRefusal::Phone,
        "PHONE_NUMBER_BANNED" => LoginRefusal::Banned,
        "PHONE_NUMBER_UNOCCUPIED" => LoginRefusal::NoAccount,
        "PHONE_CODE_INVALID" | "PHONE_CODE_EMPTY" | "CODE_INVALID" => LoginRefusal::Code,
        "PHONE_CODE_EXPIRED" | "PHONE_CODE_HASH_EMPTY" => LoginRefusal::CodeExpired,
        "PASSWORD_HASH_INVALID" => LoginRefusal::Password,
        "UPDATE_APP_TO_LOGIN" | "PHONE_PASSWORD_PROTECTED" => LoginRefusal::OfficialOnly,
        name if name.contains("FLOOD") => LoginRefusal::TooMany,
        _ => LoginRefusal::Failed,
    };
    let wait = match why {
        LoginRefusal::TooMany => error.value.unwrap_or(0),
        _ => 0,
    };
    (why, wait)
}

const fn needs_password(error: &CallError) -> bool {
    matches!(error, CallError::Rpc(e) if matches!(e.name.as_bytes(), b"SESSION_PASSWORD_NEEDED"))
}

/// Розмова з людиною.
struct Desk {
    context: Context,
    inputs: UnboundedReceiver<Input>,
}

impl Desk {
    fn show(&self, step: LoginStep) {
        self.context.tell(News::Login(step));
    }

    fn refuse(&self, why: LoginRefusal, wait: u32) {
        self.context.tell(News::Refused { why, wait });
    }

    /// Чекає на відповідь сервера, доки людина не передумає.
    async fn unless_back<T>(&mut self, request: impl Future<Output = T>) -> Result<T, Stop> {
        let mut request = pin!(request);
        loop {
            tokio::select! {
                biased;
                answer = &mut request => return Ok(answer),
                input = self.inputs.recv() => match input {
                    Some(Input::Back) => return Err(Stop::Abandoned),
                    // Натиснуте ще до відповіді: вона й буде відповіддю.
                    Some(_) => {}
                    None => std::future::pending().await,
                },
            }
        }
    }

    /// Наступне введене; з'єднання тим часом живе.
    async fn next(&mut self, gate: &mut impl Gate) -> Input {
        loop {
            tokio::select! {
                biased;
                input = self.inputs.recv() => match input {
                    Some(input) => return input,
                    // Ручки вже немає: цей вхід зараз кинуть.
                    None => std::future::pending().await,
                },
                () = gate.scanned() => {}
            }
        }
    }
}

async fn log_in(
    gate: &mut impl Gate,
    desk: &mut Desk,
    mut refused: Option<(LoginRefusal, u32)>,
) -> User {
    loop {
        desk.show(LoginStep::Phone);
        if let Some((why, wait)) = refused.take() {
            desk.refuse(why, wait);
        }
        let start = desk.next(gate).await;
        let Some(api) = desk.context.api else {
            refused = Some((LoginRefusal::NoApiId, 0));
            continue;
        };
        let result = match start {
            Input::Phone(phone) => by_phone(gate, desk, api, &phone).await,
            Input::Qr => by_qr(gate, desk, api).await,
            _ => continue,
        };
        match result {
            Ok(user) => return user,
            Err(Stop::Back) => {}
            Err(Stop::Abandoned) => gate.later(Chore::LogOut),
            Err(Stop::Refused(why, wait)) => refused = Some((why, wait)),
        }
    }
}

async fn by_phone(
    gate: &mut impl Gate,
    desk: &mut Desk,
    api: Api,
    phone: &str,
) -> Result<User, Stop> {
    let phone: String = phone.chars().filter(char::is_ascii_digit).collect();
    if phone.is_empty() {
        return Err(Stop::Refused(LoginRefusal::Phone, 0));
    }
    let request = functions::auth::SendCode {
        phone_number: phone.clone(),
        api_id: api.id,
        api_hash: api.hash.into(),
        settings: types::CodeSettings {
            allow_flashcall: false,
            current_number: false,
            allow_app_hash: false,
            allow_missed_call: false,
            allow_firebase: false,
            unknown_number: false,
            logout_tokens: None,
            token: None,
            app_sandbox: None,
        }
        .into(),
    };
    let mut sent = match desk.unless_back(once(gate, &request)).await? {
        Err(CallError::Rpc(e)) if e.name.ends_with("_MIGRATE") => {
            let dc = e.value.and_then(|dc| i32::try_from(dc).ok());
            if !dc.is_some_and(|dc| gate.go_to(dc)) {
                return Err(Stop::Refused(LoginRefusal::Failed, 0));
            }
            desk.unless_back(once(gate, &request)).await??
        }
        sent => sent?,
    };
    let mut doubt = false;
    loop {
        let code = match sent {
            enums::auth::SentCode::Code(code) => code,
            enums::auth::SentCode::Success(done) => return entered(done.authorization),
            enums::auth::SentCode::PaymentRequired(_) => {
                return Err(Stop::Refused(LoginRefusal::OfficialOnly, 0));
            }
        };
        let hash = code.phone_code_hash.clone();
        let (step, via) = code_step(&code).ok_or(Stop::Refused(LoginRefusal::OfficialOnly, 0))?;
        desk.show(step.clone());
        sent = loop {
            match desk.next(gate).await {
                Input::Back => {
                    gate.later(Chore::Cancel(functions::auth::CancelCode {
                        phone_number: phone,
                        phone_code_hash: hash,
                    }));
                    return Err(Stop::Back);
                }
                Input::Resend => {
                    let resend = functions::auth::ResendCode {
                        phone_number: phone.clone(),
                        phone_code_hash: hash.clone(),
                        reason: None,
                    };
                    match desk.unless_back(once(gate, &resend)).await? {
                        Ok(sent) => break sent,
                        Err(error) => {
                            let (why, wait) = refusal(&error);
                            desk.refuse(why, wait);
                        }
                    }
                }
                Input::Code(typed) => {
                    let request = sign_in(&phone, &hash, via, &typed);
                    let entering = enter(gate, &request, &mut doubt, CallError::is_logged_out);
                    let error = match desk.unless_back(entering).await? {
                        Ok(done) => return done,
                        Err(error) => error,
                    };
                    if needs_password(&error) {
                        return by_password(gate, desk).await;
                    }
                    match refusal(&error) {
                        // Той самий код ще діє: ввести знову.
                        (
                            why @ (LoginRefusal::Code
                            | LoginRefusal::TooMany
                            | LoginRefusal::Offline),
                            wait,
                        ) => desk.refuse(why, wait),
                        (why, wait) => return Err(Stop::Refused(why, wait)),
                    }
                }
                // Натиснуте на попередньому кроці. Відповідь має бути на все: UI на неї чекає.
                _ => desk.show(step.clone()),
            }
        };
    }
}

fn sign_in(phone: &str, hash: &str, via: CodeVia, typed: &str) -> functions::auth::SignIn {
    let code = match via {
        CodeVia::Words => typed.trim().to_owned(),
        // Код часто копіюють із пробілом чи дефісом усередині.
        _ => typed.chars().filter(|c| c.is_alphanumeric()).collect(),
    };
    let (phone_code, email_verification) = if via == CodeVia::Email {
        let code = types::EmailVerificationCode { code };
        (None, Some(code.into()))
    } else {
        (Some(code), None)
    };
    functions::auth::SignIn {
        phone_number: phone.to_owned(),
        phone_code_hash: hash.to_owned(),
        phone_code,
        email_verification,
    }
}

/// `None` — цього способу немає ніде, крім офіційних застосунків.
fn code_step(sent: &types::auth::SentCode) -> Option<(LoginStep, CodeVia)> {
    use enums::auth::SentCodeType as Type;
    let nothing = String::new;
    let (via, digits, hint) = match &sent.r#type {
        Type::App(t) => (CodeVia::App, t.length, nothing()),
        Type::Sms(t) => (CodeVia::Sms, t.length, nothing()),
        Type::Call(t) => (CodeVia::Call, t.length, nothing()),
        Type::MissedCall(t) => (CodeVia::MissedCall, t.length, shown(&t.prefix)),
        Type::EmailCode(t) => (CodeVia::Email, t.length, shown(&t.email_pattern)),
        Type::FragmentSms(t) => (CodeVia::Fragment, t.length, nothing()),
        Type::SmsWord(types::auth::SentCodeTypeSmsWord { beginning })
        | Type::SmsPhrase(types::auth::SentCodeTypeSmsPhrase { beginning }) => {
            let hint = beginning.as_deref().map(shown).unwrap_or_default();
            (CodeVia::Words, 0, hint)
        }
        Type::FlashCall(_) | Type::SetUpEmailRequired(_) | Type::FirebaseSms(_) => return None,
    };
    let resend_after = match (&sent.next_type, sent.timeout) {
        (None, _) => u32::MAX,
        (Some(_), after) => after.and_then(|s| u32::try_from(s).ok()).unwrap_or(0),
    };
    let step = LoginStep::Code {
        via,
        digits: u8::try_from(digits).unwrap_or(0),
        resend_after,
        hint,
    };
    Some((step, via))
}

async fn by_password(gate: &mut impl Gate, desk: &mut Desk) -> Result<User, Stop> {
    let get = functions::account::GetPassword {};
    let enums::account::Password::Password(asked) = desk.unless_back(ask(gate, &get)).await??;
    let step = LoginStep::Password {
        hint: asked.hint.as_deref().map(shown).unwrap_or_default(),
    };
    desk.show(step.clone());
    let mut doubt = false;
    loop {
        let typed = match desk.next(gate).await {
            Input::Password(typed) => typed,
            Input::Back => return Err(Stop::Abandoned),
            _ => {
                desk.show(step.clone());
                continue;
            }
        };
        // Число сервера одноразове й недовговічне, а пароль могли шукати довго: беремо свіже.
        let error = match desk.unless_back(ask(gate, &get)).await? {
            Ok(enums::account::Password::Password(asked)) => {
                let proof = prove(&desk.context.arena, &asked, &typed);
                drop(typed);
                wipe_call_stack();
                let password = proof.ok_or(Stop::Refused(LoginRefusal::Failed, 0))?.into();
                let check = functions::auth::CheckPassword { password };
                let entering = enter(gate, &check, &mut doubt, needs_password);
                match desk.unless_back(entering).await? {
                    Ok(done) => return done,
                    Err(error) => error,
                }
            }
            Err(error) => error,
        };
        // Решта — не про пароль: з цього кроку вже не ввійти.
        let stale = matches!(&error, CallError::Rpc(e) if e.is("SRP_ID_INVALID"));
        match refusal(&error) {
            (
                why @ (LoginRefusal::Password | LoginRefusal::TooMany | LoginRefusal::Offline),
                wait,
            ) => {
                desk.refuse(why, wait);
            }
            (why, wait) if stale => desk.refuse(why, wait),
            (why, wait) => return Err(Stop::Refused(why, wait)),
        }
    }
}

/// Доказ, що ми знаємо пароль, без самого пароля (<https://core.telegram.org/api/srp>). `None` —
/// параметри сервера не пройшли перевірок: із таких він дізнався б про пароль більше, ніж мусить.
#[inline(never)]
fn prove(
    arena: &Arena,
    asked: &types::account::Password,
    typed: &SecretBuf,
) -> Option<types::InputCheckPasswordSrp> {
    use enums::PasswordKdfAlgo::Sha256Sha256Pbkdf2Hmacsha512iter100000Sha256ModPow as Known;
    let Some(Known(algo)) = &asked.current_algo else {
        return None;
    };
    let g_b = asked.srp_b.as_deref()?;
    let p = algo.p.as_slice().try_into().ok()?;
    if !two_factor_auth::check_p_and_g(&algo.p, &algo.g) || !dh::check_dh_range(&dh::pad(g_b)?, p) {
        return None;
    }
    let mut a = arena.array::<256>().ok()?;
    OsEntropy.fill(a.expose_mut()).ok()?;
    // Сервер додає своєї випадковості на випадок, якщо наша слабка; гірше від цього не стане.
    for (ours, theirs) in a.expose_mut().iter_mut().zip(&asked.secure_random) {
        *ours ^= theirs;
    }
    let (m1, g_a) = two_factor_auth::calculate_2fa(
        &algo.salt1,
        &algo.salt2,
        &algo.p,
        &algo.g,
        g_b,
        a.expose(),
        typed.expose(),
    )?;
    Some(types::InputCheckPasswordSrp {
        srp_id: asked.srp_id?,
        a: g_a.to_vec(),
        m1: m1.to_vec(),
    })
}

async fn by_qr(gate: &mut impl Gate, desk: &mut Desk, api: Api) -> Result<User, Stop> {
    let export = functions::auth::ExportLoginToken {
        api_id: api.id,
        api_hash: api.hash.into(),
        except_ids: Vec::new(),
    };
    loop {
        let mut answer = desk.unless_back(ask(gate, &export)).await?;
        if let Ok(enums::auth::LoginToken::MigrateTo(there)) = answer {
            if !gate.go_to(there.dc_id) {
                return Err(Stop::Refused(LoginRefusal::Failed, 0));
            }
            let import = functions::auth::ImportLoginToken { token: there.token };
            answer = desk.unless_back(once(gate, &import)).await?;
            if matches!(answer, Err(CallError::Lost)) {
                answer = match desk.unless_back(who(gate)).await? {
                    Ok(user) => return user,
                    Err(error) if error.is_logged_out() => Err(CallError::Lost),
                    Err(error) => Err(error),
                };
            }
        }
        let token = match answer {
            Ok(enums::auth::LoginToken::Token(token)) => token,
            Ok(enums::auth::LoginToken::Success(done)) => return entered(done.authorization),
            Ok(enums::auth::LoginToken::MigrateTo(_)) => {
                return Err(Stop::Refused(LoginRefusal::Failed, 0));
            }
            Err(error) if needs_password(&error) => return by_password(gate, desk).await,
            Err(error) => return Err(error.into()),
        };
        desk.show(qr(&token.token).ok_or(Stop::Refused(LoginRefusal::Failed, 0))?);
        let left = token.expires.saturating_sub(gate.now()).clamp(5, 60);
        let left = Duration::from_secs(u64::from(left.unsigned_abs()));
        tokio::select! {
            biased;
            input = desk.inputs.recv() => match input {
                None => std::future::pending().await,
                Some(Input::Back) => return Err(Stop::Back),
                Some(_) => {}
            },
            // Відсканували чи строк минув — у будь-якому разі питаємо наново.
            () = gate.scanned() => {}
            () = sleep(left) => {}
        }
    }
}

/// QR-код посилання `tg://login`; `None` — токен завеликий.
fn qr(token: &[u8]) -> Option<LoginStep> {
    let link = format!("tg://login?token={}", base64url(token));
    let code = QrCode::encode_segments_advanced(
        &[QrSegment::make_bytes(link.as_bytes())],
        QrCodeEcc::Medium,
        Version::MIN,
        Version::new(QR_VERSION_MAX),
        None,
        false,
    );
    let code = code.ok()?;
    let size = code.size();
    let dark = (0..size).flat_map(|y| (0..size).map(move |x| (x, y)));
    let dark: Vec<bool> = dark.map(|(x, y)| code.get_module(x, y)).collect();
    let byte = |bits: &[bool]| {
        let bits = bits.iter().chain(std::iter::repeat(&false)).take(8);
        bits.fold(0, |byte, dark| (byte << 1) | u8::from(*dark))
    };
    Some(LoginStep::Qr {
        side: u8::try_from(size).ok()?,
        modules: dark.chunks(8).map(byte).collect(),
    })
}

/// Без знаків `=` наприкінці, як в офіційних застосунках.
fn base64url(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let bits = [16, 8, 0]
            .iter()
            .zip(chunk)
            .fold(0u32, |bits, (shift, byte)| bits | u32::from(*byte) << shift);
        for shift in [18u32, 12, 6, 0].iter().take(chunk.len().saturating_add(1)) {
            let index = usize::try_from(bits >> shift & 63).unwrap_or(0);
            out.extend(ABC.get(index).map(|c| char::from(*c)));
        }
    }
    out
}

fn entered(done: enums::auth::Authorization) -> Result<User, Stop> {
    let user = match done {
        enums::auth::Authorization::Authorization(done) => done.user,
        // Умови Telegram приймають під час реєстрації в офіційному застосунку.
        enums::auth::Authorization::SignUpRequired(_) => {
            return Err(Stop::Refused(LoginRefusal::NoAccount, 0));
        }
    };
    known(user)
}

fn known(user: enums::User) -> Result<User, Stop> {
    let enums::User::User(user) = user else {
        return Err(Stop::Refused(LoginRefusal::Failed, 0));
    };
    Ok(User {
        id: user.id,
        premium: user.premium,
        name: full_name(&user),
    })
}

/// Ім'я людини, яке можна показати.
pub(super) fn full_name(user: &types::User) -> String {
    let names = [&user.first_name, &user.last_name].into_iter().flatten();
    let name = names.map(String::as_str).collect::<Vec<_>>().join(" ");
    shown(name.trim())
}

/// Чужий текст для екрана: без керівних символів і не довший за межу протоколу. Знаки, що
/// повертають рядок задом наперед, — теж геть: ними підробляють адреси й імена.
fn shown(text: &str) -> String {
    clean(text, SHOWN_TEXT_MAX)
}

/// Так само, але не довший за `max` байтів.
pub(super) fn clean(text: &str, max: usize) -> String {
    let turns = |c| matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let mut out = String::new();
    for c in text.chars().filter(|c| !c.is_control() && !turns(*c)) {
        if out.len().saturating_add(c.len_utf8()) > max {
            break;
        }
        out.push(c);
    }
    out
}

/// З'єднання входу. Постійний ключ — свій у кожного датацентру: людина могла помилитись номером.
struct Lobby {
    context: Context,
    dc: Dc,
    keys: Vec<(i32, AuthKey)>,
    link: Option<(Link, Temporary)>,
    chores: Vec<Chore>,
}

impl Lobby {
    fn show(&self, state: State) {
        self.context.tell(News::Link(state));
    }

    async fn open(&mut self) -> Result<(), CallError> {
        if self.link.is_some() {
            return Ok(());
        }
        let api = self.context.api.ok_or(CallError::Lost)?;
        self.show(State::Connecting);
        let key = match self.keys.iter().find(|(dc, _)| *dc == self.dc.id) {
            Some((_, key)) => key.clone(),
            None => {
                let key = permanent_key(self.dc, &self.context).await?;
                self.keys.push((self.dc.id, key.clone()));
                key
            }
        };
        let (mut link, working) = Link::with_new_key(self.dc, &key, &self.context).await?;
        link.greet(api, functions::help::GetConfig {}).await?;
        self.link = Some((link, working));
        self.show(State::Online);
        Ok(())
    }

    /// Доробляє відкладене. `Err` — зв'язку немає, і воно чекає далі.
    async fn tidy(&mut self) -> Result<(), CallError> {
        while let Some(chore) = self.chores.first() {
            let body = match chore {
                Chore::Cancel(cancel) => cancel.to_bytes(),
                Chore::LogOut => functions::auth::LogOut {}.to_bytes(),
            };
            self.open().await?;
            let Some((link, _)) = &mut self.link else {
                return Err(CallError::Lost);
            };
            if let Err(error @ (CallError::Lost | CallError::NoKey)) = link.send(body).await {
                self.link = None;
                return Err(error);
            }
            self.drop_chore();
        }
        Ok(())
    }

    fn drop_chore(&mut self) {
        if !self.chores.is_empty() && matches!(self.chores.remove(0), Chore::LogOut) {
            self.link = None;
            self.keys.retain(|(dc, _)| *dc != self.dc.id);
        }
    }

    fn enter(&mut self, user: User) -> Option<Online> {
        let link = self.link.take()?;
        let place = self.keys.iter().position(|(dc, _)| *dc == self.dc.id)?;
        let (_, key) = self.keys.swap_remove(place);
        self.keys.clear();
        let account = Account {
            dc: self.dc,
            user_id: user.id,
            name: user.name,
            premium: user.premium,
            key,
            lines: Vec::new(),
        };
        Some(Online::new(&self.context, account, Some(link)))
    }
}

impl Gate for Lobby {
    async fn call(&mut self, body: Vec<u8>, again: bool) -> Result<Vec<u8>, CallError> {
        // Людина вже робить наступне. Не вийшло з першого разу — нехай: код мине сам, а ключ, з
        // яким ми, може, ввійшли, більше не беремо.
        if self.tidy().await.is_err() {
            while !self.chores.is_empty() {
                self.drop_chore();
            }
        }
        // Обрив посеред запиту — ще одна спроба новим з'єднанням. Ключа, якого сервер не знає,
        // він і запиту не прочитав.
        for last in [false, true] {
            self.open().await?;
            let Some((link, _)) = &mut self.link else {
                break;
            };
            match link.send(body.clone()).await {
                Err(CallError::NoKey) if !last => self.link = None,
                Err(CallError::Lost) if again && !last => self.link = None,
                Err(error @ (CallError::Lost | CallError::NoKey)) => {
                    self.link = None;
                    return Err(error);
                }
                answer => return answer,
            }
        }
        Err(CallError::Lost)
    }

    fn later(&mut self, chore: Chore) {
        self.chores.push(chore);
    }

    fn go_to(&mut self, dc: i32) -> bool {
        let Some(dc) = Dc::known(dc, self.dc.test) else {
            return false;
        };
        if dc != self.dc {
            self.dc = dc;
            self.link = None;
        }
        true
    }

    async fn scanned(&mut self) {
        if self.context.api.is_none() {
            return std::future::pending().await;
        }
        loop {
            let ready = match self.tidy().await {
                Ok(()) => self.open().await,
                error => error,
            };
            if let Err(error) = ready {
                let pause = sleep(error.flood().unwrap_or_default().max(PAUSE));
                tokio::select! {
                    () = pause => {}
                    () = self.context.road.changed(), if error.flood().is_none() => {}
                }
                continue;
            }
            let Some((link, _)) = &mut self.link else {
                continue;
            };
            match link.step().await {
                Ok(()) if link.take_updates().iter().any(is_login_token) => return,
                Ok(()) => {}
                Err(_) => self.link = None,
            }
        }
    }

    fn now(&self) -> i32 {
        let offset = self.link.as_ref().map_or(0, |(link, _)| link.offset());
        server_now(offset)
    }
}

const fn is_login_token(update: &UpdatesLike) -> bool {
    matches!(
        update,
        UpdatesLike::Updates(enums::Updates::UpdateShort(types::UpdateShort {
            update: enums::Update::LoginToken,
            ..
        }))
    )
}

#[cfg(test)]
mod tests;
