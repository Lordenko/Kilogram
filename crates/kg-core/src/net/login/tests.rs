//! Вхід за сценарієм: сервер — черга відповідей, людина — черга введеного.

use std::collections::VecDeque;

use grammers_mtsender::RpcError;
use grammers_tl_types::enums::auth::{Authorization, LoginToken, SentCode, SentCodeType};
use grammers_tl_types::{Identifiable, Serializable};
use kg_ipc::QR_SIDE_MAX;
use tokio::sync::mpsc::UnboundedSender;

use super::*;
use crate::mailbox::{Inbox, mailbox};
use crate::net::keys;
use crate::seat::Seat;

/// Відповідь на запит із таким конструктором.
type Answer = (u32, Result<Vec<u8>, CallError>);

#[derive(Default)]
struct Script {
    answers: VecDeque<Answer>,
    /// Скільки разів «відсканували».
    scans: u32,
    visited: Vec<i32>,
    asked: Vec<Vec<u8>>,
    /// Що лишилось доробити.
    chores: Vec<&'static str>,
}

impl Script {
    fn on<R: RemoteCall + Identifiable>(mut self, answer: R::Return) -> Self
    where
        R::Return: Serializable,
    {
        self.answers
            .push_back((R::CONSTRUCTOR_ID, Ok(answer.to_bytes())));
        self
    }

    fn fail<R: Identifiable>(mut self, name: &str, value: Option<u32>) -> Self {
        let error = RpcError {
            code: 400,
            name: name.into(),
            value,
            caused_by: None,
        };
        self.answers
            .push_back((R::CONSTRUCTOR_ID, Err(CallError::Rpc(error))));
        self
    }

    /// Запит дійшов, а відповідь загубилась.
    fn lose<R: Identifiable>(mut self) -> Self {
        let lost = Err(CallError::Lost);
        self.answers.push_back((R::CONSTRUCTOR_ID, lost));
        self
    }

    fn asked<R: Identifiable + Deserializable>(&self, index: usize) -> R {
        let (id, rest) = self.asked.get(index).unwrap().split_first_chunk().unwrap();
        assert_eq!(u32::from_le_bytes(*id), R::CONSTRUCTOR_ID);
        R::from_bytes(rest).unwrap()
    }
}

impl Gate for Script {
    async fn call(&mut self, body: Vec<u8>, again: bool) -> Result<Vec<u8>, CallError> {
        // Сценарій скінчився — сервер мовчить.
        let Some((expected, answer)) = self.answers.pop_front() else {
            self.asked.push(body);
            return std::future::pending().await;
        };
        assert!(body.starts_with(&expected.to_le_bytes()));
        let safe = [
            GetPassword::CONSTRUCTOR_ID,
            GetUsers::CONSTRUCTOR_ID,
            ExportLoginToken::CONSTRUCTOR_ID,
        ];
        assert_eq!(again, safe.contains(&expected), "repeated blindly");
        self.asked.push(body);
        answer
    }

    fn later(&mut self, chore: Chore) {
        self.chores.push(match chore {
            Chore::Cancel(_) => "cancel",
            Chore::LogOut => "log out",
        });
    }

    fn go_to(&mut self, dc: i32) -> bool {
        self.visited.push(dc);
        Dc::known(dc, false).is_some()
    }

    async fn scanned(&mut self) {
        match self.scans.checked_sub(1) {
            Some(left) => self.scans = left,
            None => std::future::pending().await,
        }
    }

    fn now(&self) -> i32 {
        1_000
    }
}

/// Третій — канал введеного: закритий означав би, що вхід уже кинули.
fn desk(inputs: Vec<Input>) -> (Desk, Inbox<(Seat, News)>, UnboundedSender<Input>) {
    let (outbox, news) = mailbox().unwrap();
    let context = Context {
        arena: crate::test_arena(16 * 1024),
        news: outbox,
        seat: std::rc::Rc::default(),
        road: super::super::route::Road::new(super::super::Route::Unknown).0,
        clock: std::rc::Rc::default(),
        api: Some(Api {
            id: 1,
            hash: "hash",
        }),
        times: &keys::TIMES,
        test: false,
    };
    let (to, from) = tokio::sync::mpsc::unbounded_channel();
    for input in inputs {
        assert!(to.send(input).is_ok());
    }
    let desk = Desk {
        context,
        inputs: from,
    };
    (desk, news, to)
}

/// Проганяє вхід до кінця сценарію. `None` — людина ще нічого більше не ввела.
fn play(script: &mut Script, desk: &mut Desk) -> Option<User> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let user = runtime.block_on(async {
        let login = log_in(script, desk, None);
        tokio::time::timeout(Duration::from_millis(500), login)
            .await
            .ok()
    });
    assert!(script.answers.is_empty());
    user
}

/// Що побачила людина: кроки й відмови коротко.
fn seen(news: &Inbox<(Seat, News)>) -> Vec<String> {
    let mut out = Vec::new();
    while let Ok(Some((_, news))) = news.next() {
        out.push(match news {
            News::Login(LoginStep::Phone) => "phone".into(),
            News::Login(LoginStep::Qr { .. }) => "qr".into(),
            News::Login(LoginStep::Code { via, digits, .. }) => format!("code {via:?} {digits}"),
            News::Login(LoginStep::Password { hint }) => format!("password {hint}"),
            News::Refused { why, wait } => format!("{why:?} {wait}"),
            _ => "?".into(),
        });
    }
    out
}

fn code(r#type: SentCodeType) -> SentCode {
    types::auth::SentCode {
        r#type,
        phone_code_hash: "h".into(),
        next_type: None,
        timeout: None,
    }
    .into()
}

fn app_code() -> SentCode {
    code(types::auth::SentCodeTypeApp { length: 5 }.into())
}

fn done() -> Authorization {
    types::auth::Authorization {
        setup_password_required: false,
        otherwise_relogin_days: None,
        tmp_sessions: None,
        future_auth_token: None,
        user: me(),
    }
    .into()
}

fn me() -> enums::User {
    // Поле за полем у `User` кілька десятків; порожній — з байтів: усі прапорці скинуто.
    let mut bytes = types::User::CONSTRUCTOR_ID.to_le_bytes().to_vec();
    bytes.extend((1u32 << 1).to_le_bytes());
    bytes.extend(0u32.to_le_bytes());
    bytes.extend(77i64.to_le_bytes());
    bytes.extend(String::from("Оля\u{7}").to_bytes());
    enums::User::from_bytes(&bytes).unwrap()
}

/// Параметри, які віддає справжній сервер: `p` — той самий, що в документації.
fn password(srp_id: i64) -> enums::account::Password {
    let p = include_str!("prime.hex").trim().as_bytes();
    let byte = |hex| u8::from_str_radix(str::from_utf8(hex).unwrap(), 16).unwrap();
    let p = p.chunks(2).map(byte);
    types::account::Password {
        has_recovery: false,
        has_secure_values: false,
        has_password: true,
        current_algo: Some(
            types::PasswordKdfAlgoSha256Sha256Pbkdf2Hmacsha512iter100000Sha256ModPow {
                salt1: vec![1; 40],
                salt2: vec![2; 16],
                g: 3,
                p: p.collect(),
            }
            .into(),
        ),
        srp_b: Some(vec![0x42; 256]),
        srp_id: Some(srp_id),
        hint: Some("кіт\n".into()),
        email_unconfirmed_pattern: None,
        new_algo: enums::PasswordKdfAlgo::Unknown,
        new_secure_algo: enums::SecurePasswordKdfAlgo::Unknown,
        secure_random: vec![9; 256],
        pending_reset_date: None,
        login_email_pattern: None,
    }
    .into()
}

fn typed(text: &str) -> Input {
    let arena = crate::test_arena(4096);
    let mut place = arena.buf(text.len()).unwrap();
    place.extend_from_slice(text.as_bytes()).unwrap();
    Input::Password(place)
}

use functions::account::GetPassword;
use functions::auth::{
    CheckPassword, ExportLoginToken, ImportLoginToken, ResendCode, SendCode, SignIn,
};
use functions::users::GetUsers;

#[test]
fn phone_code_and_cloud_password() {
    let mut script = Script::default()
        .fail::<SendCode>("PHONE_MIGRATE", Some(4))
        .on::<SendCode>(app_code())
        .fail::<SignIn>("PHONE_CODE_INVALID", None)
        .fail::<SignIn>("SESSION_PASSWORD_NEEDED", None)
        .on::<GetPassword>(password(1))
        .on::<GetPassword>(password(2))
        .fail::<CheckPassword>("PASSWORD_HASH_INVALID", None)
        .on::<GetPassword>(password(3))
        .on::<CheckPassword>(done());
    let (mut desk, news, _to) = desk(vec![
        Input::Phone("+380 (00) 000-00-00".into()),
        Input::Code("11111".into()),
        Input::Code("22-2 22".into()),
        typed("не той"),
        typed("той"),
    ]);
    let user = play(&mut script, &mut desk).unwrap();
    assert_eq!((user.id, user.name.as_str()), (77, "Оля"));
    assert_eq!(script.visited, [4]);
    assert_eq!(script.asked::<SendCode>(1).phone_number, "380000000000");
    let sign_in = script.asked::<SignIn>(3);
    assert_eq!(sign_in.phone_code.as_deref(), Some("22222"));
    // Доказ — для того числа, яке сервер дав останнім.
    let enums::InputCheckPasswordSrp::Srp(proof) = script.asked::<CheckPassword>(8).password else {
        panic!("empty proof");
    };
    assert_eq!((proof.srp_id, proof.a.len()), (3, 256));
    assert_eq!(
        seen(&news),
        [
            "phone",
            "code App 5",
            "Code 0",
            "password кіт",
            "Password 0"
        ]
    );
    assert_eq!(desk.context.arena.in_use(), 0);
}

#[test]
fn qr_code_follows_the_account_to_its_data_center() {
    let token = |token: &[u8]| {
        types::auth::LoginToken {
            expires: 1_030,
            token: token.to_vec(),
        }
        .into()
    };
    let there = types::auth::LoginTokenMigrateTo {
        dc_id: 5,
        token: vec![8; 32],
    };
    let entered = types::auth::LoginTokenSuccess {
        authorization: done(),
    };
    let mut script = Script::default()
        .on::<ExportLoginToken>(token(&[1; 32]))
        .on::<ExportLoginToken>(LoginToken::MigrateTo(there))
        .on::<ImportLoginToken>(LoginToken::Success(entered));
    script.scans = 1;
    let (mut desk, news, _to) = desk(vec![Input::Qr]);
    assert_eq!(play(&mut script, &mut desk).unwrap().id, 77);
    assert_eq!(script.visited, [5]);
    assert_eq!(script.asked::<ImportLoginToken>(2).token, [8; 32]);
    assert_eq!(seen(&news), ["phone", "qr"]);
}

#[test]
fn qr_code_is_renewed_when_it_expires() {
    let token = |n: u8| {
        LoginToken::Token(types::auth::LoginToken {
            expires: 0,
            token: vec![n; 32],
        })
    };
    let mut script = Script::default();
    let (mut desk, news, _to) = desk(vec![Input::Qr]);
    // Строк минув за годинником сервера — все одно не частіше ніж раз на 5 секунд.
    script = script.on::<ExportLoginToken>(token(1));
    assert!(play(&mut script, &mut desk).is_none());
    assert_eq!(seen(&news), ["phone", "qr"]);
}

#[test]
fn refusals_name_the_reason() {
    let sign_up = types::auth::AuthorizationSignUpRequired {
        terms_of_service: None,
    };
    let mut script = Script::default()
        .fail::<SendCode>("FLOOD_WAIT", Some(31))
        .fail::<SendCode>("PHONE_NUMBER_BANNED", None)
        .fail::<SendCode>("NETWORK_MIGRATE", Some(9))
        .on::<SendCode>(app_code())
        .on::<SignIn>(sign_up.into())
        .on::<SendCode>(app_code())
        .fail::<SignIn>("PHONE_CODE_EXPIRED", None);
    let phone = || Input::Phone("1".into());
    let (mut desk, news, _to) = desk(vec![
        phone(),
        phone(),
        phone(),
        Input::Phone("+".into()),
        phone(),
        Input::Code("1".into()),
        phone(),
        Input::Code("1".into()),
    ]);
    assert!(play(&mut script, &mut desk).is_none());
    let refused: Vec<String> = seen(&news)
        .into_iter()
        .filter(|line| line != "phone" && !line.starts_with("code "))
        .collect();
    assert_eq!(
        refused,
        [
            "TooMany 31",
            "Banned 0",
            "Failed 0",
            "Phone 0",
            "NoAccount 0",
            "CodeExpired 0"
        ]
    );
}

#[test]
fn code_by_email_words_and_the_way_back() {
    let email = types::auth::SentCodeTypeEmailCode {
        apple_signin_allowed: false,
        google_signin_allowed: false,
        email_pattern: "a***@b".into(),
        length: 6,
        reset_available_period: None,
        reset_pending_date: None,
    };
    let words = types::auth::SentCodeTypeSmsPhrase {
        beginning: Some("Два".into()),
    };
    let mut script = Script::default()
        .on::<SendCode>(code(email.into()))
        .fail::<SignIn>("CODE_INVALID", None)
        .on::<ResendCode>(code(words.into()))
        .fail::<SignIn>("PHONE_CODE_INVALID", None);
    let (mut desk, news, _to) = desk(vec![
        Input::Phone("1".into()),
        // Друге натискання: крок уже інший.
        Input::Phone("1".into()),
        Input::Code("123456".into()),
        Input::Resend,
        Input::Code(" Два слова ".into()),
        Input::Back,
    ]);
    assert!(play(&mut script, &mut desk).is_none());
    let by_email = script.asked::<SignIn>(1);
    assert!(by_email.phone_code.is_none() && by_email.email_verification.is_some());
    let by_words = script.asked::<SignIn>(3);
    assert_eq!(by_words.phone_code.as_deref(), Some("Два слова"));
    // Скасування коду людину не затримує.
    assert_eq!(script.chores, ["cancel"]);
    assert_eq!(
        seen(&news),
        [
            "phone",
            "code Email 6",
            "code Email 6",
            "Code 0",
            "code Words 0",
            "Code 0",
            "phone"
        ]
    );
}

/// Відповідь на вхід загубилась: удруге код не надсилаємо, а питаємо, чи ми вже ввійшли.
#[test]
fn a_lost_answer_is_checked_and_not_repeated() {
    let mut script = Script::default()
        .on::<SendCode>(app_code())
        // Не дійшло.
        .lose::<SignIn>()
        .fail::<GetUsers>("AUTH_KEY_UNREGISTERED", None)
        // Дійшло, але про це дізнались не одразу.
        .lose::<SignIn>()
        .lose::<GetUsers>()
        .fail::<GetUsers>("SESSION_PASSWORD_NEEDED", None)
        .on::<GetPassword>(password(1))
        // Зв'язок зникав і тут, а число сервера встигло застаріти: крок лишається.
        .lose::<GetPassword>()
        .on::<GetPassword>(password(2))
        .fail::<CheckPassword>("SRP_ID_INVALID", None)
        .on::<GetPassword>(password(3))
        .lose::<CheckPassword>()
        .on::<GetUsers>(vec![me()]);
    let code = || Input::Code("11111".into());
    let (mut desk, news, _to) = desk(vec![
        Input::Phone("1".into()),
        code(),
        code(),
        code(),
        typed("пароль"),
        typed("пароль"),
        typed("пароль"),
    ]);
    assert_eq!(play(&mut script, &mut desk).unwrap().id, 77);
    assert_eq!(
        seen(&news),
        [
            "phone",
            "code App 5",
            "Offline 0",
            "Offline 0",
            "password кіт",
            "Offline 0",
            "Failed 0"
        ]
    );
}

/// «Назад» спрацьовує одразу, хоч сервер і мовчить, а вхід, який він міг прийняти, скасовується.
#[test]
fn back_does_not_wait_for_the_server() {
    let mut script = Script::default()
        .on::<SendCode>(app_code())
        .fail::<SignIn>("PHONE_CODE_INVALID", None);
    let code = || Input::Code("11111".into());
    let (mut desk, news, _to) = desk(vec![
        Input::Phone("1".into()),
        code(),
        code(),
        // Натиснуте двічі.
        code(),
        Input::Back,
    ]);
    assert!(play(&mut script, &mut desk).is_none());
    assert_eq!(script.asked.len(), 3);
    assert_eq!(script.chores, ["log out"]);
    assert_eq!(seen(&news), ["phone", "code App 5", "Code 0", "phone"]);
}

/// Параметри 2FA, з яких сервер міг би дізнатись про пароль, — не в роботу.
#[test]
fn unsafe_password_parameters_are_refused() {
    let arena = crate::test_arena(4096);
    let Input::Password(typed) = typed("пароль") else {
        unreachable!();
    };
    let enums::account::Password::Password(good) = password(1);
    assert!(prove(&arena, &good, &typed).is_some());
    let with = |change: &dyn Fn(&mut types::account::Password)| {
        let enums::account::Password::Password(mut asked) = password(1);
        change(&mut asked);
        prove(&arena, &asked, &typed)
    };
    assert!(with(&|a| a.srp_b = Some(vec![1])).is_none());
    assert!(with(&|a| a.srp_b = Some(vec![0xff; 256])).is_none());
    assert!(with(&|a| a.srp_b = Some(vec![1; 300])).is_none());
    assert!(with(&|a| a.current_algo = Some(enums::PasswordKdfAlgo::Unknown)).is_none());
    assert!(
        with(&|a| {
            if let Some(
                enums::PasswordKdfAlgo::Sha256Sha256Pbkdf2Hmacsha512iter100000Sha256ModPow(algo),
            ) = &mut a.current_algo
            {
                *algo.p.last_mut().unwrap() ^= 2;
            }
        })
        .is_none()
    );
}

#[test]
fn build_without_an_api_id_says_so() {
    let (mut desk, news, _to) = desk(vec![Input::Qr]);
    desk.context.api = None;
    assert!(play(&mut Script::default(), &mut desk).is_none());
    assert_eq!(seen(&news), ["phone", "phone", "NoApiId 0"]);
}

/// Матрицю прочитано `zbarimg`: `tg://login?token=AQEB…`.
#[test]
fn qr_code_is_the_known_one() {
    let Some(LoginStep::Qr { side, modules }) = qr(&[1; 32]) else {
        panic!("no code");
    };
    let hex: String = modules.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!((side, hex.as_str()), (33, include_str!("qr.hex").trim()));
    assert!(side <= QR_SIDE_MAX);
    // Найдовший, що ще влазить у версію 10, і завеликий.
    assert!(qr(&[0; 140]).is_some() && qr(&[0; 200]).is_none());
}

#[test]
fn texts_from_the_server_are_trimmed() {
    assert_eq!(shown("a\u{1b}[31m\n\u{202e}б"), "a[31mб");
    assert!(shown(&"я".repeat(SHOWN_TEXT_MAX)).len() <= SHOWN_TEXT_MAX);
    assert_eq!(base64url(&[0xfb, 0xff, 0xfe, 0]), "-__-AA");
    assert_eq!(base64url(b""), "");
}
