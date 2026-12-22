#![allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]

use kg_crypto::OsEntropy;
use kg_e2e::dh::SharedKey;
use tl::RemoteCall;
use tl::{Deserializable, Identifiable};

use super::*;
use crate::engine::{Order, Word, word};

/// Та сама група, що її роздає Telegram.
fn config() -> Vec<u8> {
    let config = tl::types::messages::DhConfig {
        g: 3,
        p: grammers_crypto::dh::TELEGRAM_PRIME.to_vec(),
        version: 3,
        random: vec![7; 256],
    };
    tl::enums::messages::DhConfig::Config(config).to_bytes()
}

const CALLER: i64 = 10;
const CALLEE: i64 = 20;
const CALL: (i64, i64) = (77, 88);

struct Phone {
    calls: Calls,
    arena: Arena,
    now: Instant,
    /// Запити, на які ще не відповіли.
    asked: VecDeque<(Ask, Vec<u8>)>,
    engine: Option<Box<Start>>,
    signals: Vec<Vec<u8>>,
    shown: Vec<Shown>,
    stops: usize,
}

impl Phone {
    fn new() -> Self {
        Self {
            calls: Calls::new(true),
            arena: Arena::new(64 * 1024).unwrap(),
            now: Instant::now(),
            asked: VecDeque::new(),
            engine: None,
            signals: Vec::new(),
            shown: Vec::new(),
            stops: 0,
        }
    }

    fn run(&mut self) {
        while let Some(what) = self.calls.pop() {
            match what {
                Do::Ask(ask, body) => self.asked.push_back((ask, body)),
                Do::Engine(start) => assert!(self.engine.replace(start).is_none()),
                Do::Signal(data) => self.signals.push(data),
                Do::Stop => self.stops += 1,
                Do::Show(shown) => self.shown.push(shown),
            }
        }
    }

    fn dial(&mut self, contact: bool) {
        assert!(self.calls.dial(CALLEE, false, self.now));
        let to = tl::enums::InputUser::UserSelf;
        self.calls.reach(self.calls.number(), Some(to), self.now);
        self.calls.known(CALLEE, contact);
        self.run();
    }

    /// Наступний запит мусить бути саме таким.
    fn request<R: RemoteCall + Deserializable + Identifiable>(&mut self) -> (Ask, R) {
        let (ask, body) = self.asked.pop_front().expect("nothing was asked");
        assert_eq!(body[..4], R::CONSTRUCTOR_ID.to_le_bytes());
        (ask, R::from_bytes(&body[4..]).unwrap())
    }

    fn give(&mut self, ask: Ask, body: &[u8]) {
        let (arena, now) = (&self.arena, self.now);
        self.calls.answered(ask, body, arena, &mut OsEntropy, now);
        self.run();
    }

    fn give_group(&mut self) {
        let (ask, _) = self.request::<messages::GetDhConfig>();
        self.give(ask, &config());
    }

    fn give_call(&mut self, ask: Ask, call: PhoneCall) {
        let users = Vec::new();
        let answer = tl::types::phone::PhoneCall {
            phone_call: call,
            users,
        };
        self.give(ask, &tl::enums::phone::PhoneCall::Call(answer).to_bytes());
    }

    fn update(&mut self, call: PhoneCall) {
        self.calls.update(call, &self.arena, self.now);
        self.calls.known(CALLER, true);
        self.run();
    }

    fn stage(&self) -> Stage {
        self.shown.last().unwrap().stage
    }

    fn pass(&mut self, seconds: u64) {
        self.now += Duration::from_secs(seconds);
        self.calls.tick(self.now);
        self.run();
    }
}

fn waiting(received: bool) -> PhoneCall {
    PhoneCall::Waiting(tl::types::PhoneCallWaiting {
        video: false,
        id: CALL.0,
        access_hash: CALL.1,
        date: 0,
        admin_id: CALLER,
        participant_id: CALLEE,
        protocol: protocol(),
        receive_date: received.then_some(1),
    })
}

fn requested(id: i64, g_a_hash: Vec<u8>) -> PhoneCall {
    PhoneCall::Requested(tl::types::PhoneCallRequested {
        video: false,
        id,
        access_hash: CALL.1,
        date: 0,
        admin_id: CALLER,
        participant_id: CALLEE,
        g_a_hash,
        protocol: protocol(),
    })
}

fn accepted(g_b: Vec<u8>) -> PhoneCall {
    PhoneCall::Accepted(tl::types::PhoneCallAccepted {
        video: false,
        id: CALL.0,
        access_hash: CALL.1,
        date: 0,
        admin_id: CALLER,
        participant_id: CALLEE,
        g_b,
        protocol: protocol(),
    })
}

fn discarded(reason: Option<Reason>) -> PhoneCall {
    PhoneCall::Discarded(tl::types::PhoneCallDiscarded {
        need_rating: false,
        need_debug: true,
        video: false,
        id: CALL.0,
        reason,
        duration: None,
    })
}

fn ready(g_a: Vec<u8>, key_fingerprint: i64) -> tl::types::PhoneCall {
    let reflector = |id: i64, ip: &str| {
        tl::enums::PhoneConnection::Connection(tl::types::PhoneConnection {
            tcp: false,
            id,
            ip: ip.to_owned(),
            ipv6: "2001:db8::1".to_owned(),
            port: 598,
            peer_tag: vec![0xab; 16],
        })
    };
    tl::types::PhoneCall {
        p2p_allowed: true,
        video: false,
        conference_supported: false,
        id: CALL.0,
        access_hash: CALL.1,
        date: 0,
        admin_id: CALLER,
        participant_id: CALLEE,
        g_a_or_b: g_a,
        key_fingerprint,
        protocol: tl::types::PhoneCallProtocol {
            udp_p2p: true,
            udp_reflector: true,
            min_layer: 65,
            max_layer: 92,
            library_versions: vec!["11.0.0".to_owned()],
        }
        .into(),
        connections: vec![reflector(900, "192.0.2.1"), reflector(-5, "192.0.2.2")],
        start_date: 0,
        custom_parameters: None,
    }
}

/// Двоє домовились про ключ; рушії вже запущено.
fn talk(contact: bool) -> (Phone, Phone) {
    let (mut a, mut b) = (Phone::new(), Phone::new());
    a.dial(contact);
    assert_eq!(a.stage(), Stage::Dialing);
    a.give_group();
    let (ask, offer) = a.request::<phone::RequestCall>();
    a.give_call(ask, waiting(false));
    b.update(requested(CALL.0, offer.g_a_hash));
    assert_eq!(b.stage(), Stage::Incoming);
    assert_eq!(b.shown.last().unwrap().peer.user, CALLER);
    b.request::<phone::ReceivedCall>();
    a.update(waiting(true));
    assert_eq!(a.stage(), Stage::Ringing);
    b.calls.answer(b.now);
    b.run();
    b.give_group();
    let (ask, answer) = b.request::<phone::AcceptCall>();
    b.give_call(ask, waiting(true));
    a.update(accepted(answer.g_b));
    let (ask, confirm) = a.request::<phone::ConfirmCall>();
    let ready = ready(confirm.g_a, confirm.key_fingerprint);
    a.give_call(ask, PhoneCall::Call(ready.clone()));
    b.update(PhoneCall::Call(ready));
    (a, b)
}

fn frame(phone: &Phone) -> Vec<u8> {
    let mut frame = Vec::new();
    let start = phone.engine.as_ref().unwrap();
    start.write(true, &mut frame).unwrap();
    frame
}

#[test]
fn two_people_get_one_key_and_the_same_emoji() {
    let (a, b) = talk(true);
    let (ours, theirs) = (a.shown.last().unwrap(), b.shown.last().unwrap());
    assert_eq!(ours.stage, Stage::Connecting);
    assert!(ours.emoji.is_some() && ours.emoji == theirs.emoji);
    assert!(ours.direct && theirs.direct);
    let (ours, theirs) = (frame(&a), frame(&b));
    // Голова, версія, ключ, а тоді прапорці: хто дзвонив — єдина різниця.
    let key = 6 + 7..6 + 7 + 256;
    assert_eq!(&ours[6..13], b"\x0611.0.0");
    assert_eq!(ours[key.clone()], theirs[key]);
    assert_eq!((ours[269], theirs[269]), (1 | 2 | 4, 2 | 4));
    assert_eq!(ours[270..], theirs[270..]);
    let len = u32::from_le_bytes(ours[..4].try_into().unwrap());
    assert_eq!(usize::try_from(len).unwrap(), ours.len() - 6);
    // Реле рахують за id як без знака: від'ємний — другий.
    assert_eq!(ours[270], 4);
    assert_eq!(ours[271..=274], [1, 1, 0x56, 2]);
    let text = String::from_utf8_lossy(&ours[270..]).into_owned();
    let tag = "ab".repeat(16);
    assert!(text.contains(&format!("\x09192.0.2.1\x09reflector\x20{tag}")));
}

#[test]
fn a_stranger_never_sees_our_address() {
    let (a, b) = talk(false);
    assert!(!a.shown.last().unwrap().direct);
    // Те, чи напряму, кожен вирішує сам.
    assert!(b.shown.last().unwrap().direct);
    let (mut a, _) = talk(true);
    a.calls.hang_up(a.now);
    a.calls.set_direct(false);
    a.run();
    a.engine = None;
    a.dial(true);
    let (ask, _) = a.request::<phone::DiscardCall>();
    assert!(matches!(ask, Ask::Tell(_)));
    let (ask, same) = a.request::<messages::GetDhConfig>();
    assert_eq!(same.version, 3);
    let random = vec![1; 256];
    let same = tl::types::messages::DhConfigNotModified { random };
    a.give(
        ask,
        &tl::enums::messages::DhConfig::NotModified(same).to_bytes(),
    );
    a.request::<phone::RequestCall>();
}

#[test]
fn a_call_goes_through_its_stages() {
    let (mut a, _) = talk(true);
    a.calls.engine_signal(vec![1, 2]);
    a.run();
    let (ask, sent) = a.request::<phone::SendSignalingData>();
    assert_eq!(sent.data, [1, 2]);
    assert!(matches!(ask, Ask::Signal(_)));
    a.calls.signal(CALL.0, vec![3]);
    a.calls.signal(CALL.0 + 1, vec![4]);
    a.run();
    assert_eq!(a.signals, [[3]]);
    let talk = [
        (Link::Waiting, Stage::Connecting),
        (Link::Established, Stage::Talking),
        (Link::Reconnecting, Stage::Reconnecting),
        (Link::Established, Stage::Talking),
    ];
    for (link, stage) in talk {
        a.calls.engine_link(link, a.now);
        a.run();
        assert_eq!(a.stage(), stage);
    }
    assert_eq!(a.calls.deadline(), None);
    a.pass(3600);
    a.calls.hang_up(a.now);
    a.run();
    let (_, bye) = a.request::<phone::DiscardCall>();
    assert_eq!((bye.duration, bye.reason), (3600, Reason::Hangup));
    assert_eq!((a.stage(), a.stops), (Stage::Ended(End::HungUp), 1));
    // Після кінця нічого вже не діє.
    a.calls.engine_signal(vec![5]);
    a.update(discarded(Some(Reason::Hangup)));
    a.calls.hang_up(a.now);
    a.run();
    assert!(a.asked.is_empty() && !a.calls.is_active());
}

#[test]
fn updates_may_outrun_answers() {
    let (mut a, mut b) = (Phone::new(), Phone::new());
    a.dial(true);
    a.give_group();
    let (ask, offer) = a.request::<phone::RequestCall>();
    b.update(requested(CALL.0, offer.g_a_hash));
    b.request::<phone::ReceivedCall>();
    b.calls.answer(b.now);
    b.run();
    b.give_group();
    let (_, answer) = b.request::<phone::AcceptCall>();
    // Відповідь на запит ще летить, а оновлення вже тут. Чуже — теж.
    a.update(waiting(true));
    a.update(accepted(answer.g_b));
    a.update(PhoneCall::Empty(tl::types::PhoneCallEmpty { id: 1 }));
    assert!(a.asked.is_empty());
    a.give_call(ask, waiting(false));
    let (ask, confirm) = a.request::<phone::ConfirmCall>();
    // І те, що каже рушій співрозмовника, теж може прийти раніше за сервери.
    b.calls.signal(CALL.0, vec![1]);
    b.calls.signal(CALL.0, vec![2]);
    let ready = ready(confirm.g_a, confirm.key_fingerprint);
    b.update(PhoneCall::Call(ready.clone()));
    assert_eq!(b.signals, [[1], [2]]);
    // Відповідь і оновлення кажуть те саме: рушій — один.
    a.update(PhoneCall::Call(ready.clone()));
    a.give_call(ask, PhoneCall::Call(ready));
    assert!(a.engine.is_some());
}

#[test]
fn a_man_in_the_middle_ends_the_call() {
    // Інше число, ніж обіцяли; інший відбиток; число поза межами.
    for (g_a, fingerprint) in [(vec![5; 256], 0), (Vec::new(), 1), (vec![0; 256], 0)] {
        let mut b = Phone::new();
        b.update(requested(CALL.0, vec![9; 32]));
        b.request::<phone::ReceivedCall>();
        b.calls.answer(b.now);
        b.run();
        b.give_group();
        b.request::<phone::AcceptCall>();
        b.update(PhoneCall::Call(ready(g_a, fingerprint)));
        assert_eq!(b.stage(), Stage::Ended(End::Unsafe));
        let (_, bye) = b.request::<phone::DiscardCall>();
        assert_eq!(bye.reason, Reason::Disconnect);
        assert!(b.engine.is_none());
        assert_eq!(b.arena.in_use(), 0);
    }
    let mut a = Phone::new();
    a.dial(true);
    a.give_group();
    let (ask, _) = a.request::<phone::RequestCall>();
    a.give_call(ask, waiting(false));
    a.update(accepted(vec![1]));
    assert_eq!(a.stage(), Stage::Ended(End::Unsafe));
    // Група, яку сервер вигадав.
    let mut a = Phone::new();
    a.dial(true);
    let (ask, _) = a.request::<messages::GetDhConfig>();
    let mut bad = config();
    let last = bad.len() - 300;
    bad[last] ^= 1;
    a.give(ask, &bad);
    assert_eq!(a.stage(), Stage::Ended(End::Unsafe));
    assert!(!a.calls.is_active());
}

#[test]
fn a_cancelled_call_is_cancelled_on_the_server_too() {
    let mut a = Phone::new();
    a.dial(true);
    a.give_group();
    let (ask, _) = a.request::<phone::RequestCall>();
    a.calls.hang_up(a.now);
    a.run();
    // Номера ще немає: казати серверу нема про що.
    assert!(a.asked.is_empty());
    a.give_call(ask, waiting(false));
    let (_, bye) = a.request::<phone::DiscardCall>();
    let tl::enums::InputPhoneCall::Call(peer) = bye.peer;
    assert_eq!((peer.id, bye.reason), (CALL.0, Reason::Missed));
    assert_eq!(a.shown.len(), 2);
}

/// Без зв'язку дзвінок видно, його можна скасувати, і сам він потім не піде.
#[test]
fn a_call_without_the_network_does_not_wait_forever() {
    let to = || Some(tl::enums::InputUser::UserSelf);
    let mut a = Phone::new();
    assert!(a.calls.dial(CALLEE, true, a.now));
    a.run();
    assert_eq!(a.stage(), Stage::Dialing);
    let first = a.calls.number();
    a.calls.hang_up(a.now);
    a.run();
    assert_eq!(a.stage(), Stage::Ended(End::HungUp));
    a.calls.reach(first, to(), a.now);
    // Другий дзвінок не бере того, що знайдено для першого.
    assert!(a.calls.dial(CALLEE, true, a.now));
    let second = a.calls.number();
    a.calls.reach(first, to(), a.now);
    a.run();
    assert!(first != second && a.asked.is_empty());
    a.pass(20);
    assert_eq!(a.stage(), Stage::Ended(End::Lost));
    a.calls.reach(second, to(), a.now);
    // Людини, якої ми не знаємо, немає.
    assert!(a.calls.dial(CALLEE, true, a.now));
    a.calls.reach(a.calls.number(), None, a.now);
    a.run();
    assert_eq!(a.stage(), Stage::Ended(End::Failed));
    assert!(a.asked.is_empty() && !a.calls.is_active());
}

#[test]
fn a_second_call_hears_busy() {
    let (mut a, _) = talk(true);
    a.update(requested(CALL.0 + 1, vec![9; 32]));
    let (_, bye) = a.request::<phone::DiscardCall>();
    let tl::enums::InputPhoneCall::Call(peer) = bye.peer;
    assert_eq!((peer.id, bye.reason), (CALL.0 + 1, Reason::Busy));
    assert!(!a.calls.dial(CALLEE, false, a.now));
    assert_eq!(a.stage(), Stage::Connecting);
}

#[test]
fn silence_ends_a_call() {
    // Сервер мовчить.
    let mut a = Phone::new();
    a.dial(true);
    a.pass(19);
    assert_eq!(a.stage(), Stage::Dialing);
    a.pass(1);
    assert_eq!(a.stage(), Stage::Ended(End::Missed));
    // Дзвонить, і ніхто не бере.
    let mut a = Phone::new();
    a.dial(true);
    a.give_group();
    let (ask, _) = a.request::<phone::RequestCall>();
    a.give_call(ask, waiting(true));
    a.pass(89);
    assert_eq!(a.stage(), Stage::Ringing);
    a.pass(1);
    let (_, bye) = a.request::<phone::DiscardCall>();
    assert_eq!(bye.reason, Reason::Missed);
    // Нам дзвонять, і ми не беремо: про це скаже той, хто дзвонив.
    let mut b = Phone::new();
    b.update(requested(CALL.0, vec![9; 32]));
    b.request::<phone::ReceivedCall>();
    b.pass(90);
    assert_eq!(b.stage(), Stage::Ended(End::Missed));
    assert!(b.asked.is_empty());
    // Рушій так і не з'єднався.
    let (mut a, _) = talk(true);
    a.pass(30);
    assert_eq!((a.stage(), a.stops), (Stage::Ended(End::Lost), 1));
}

#[test]
fn the_reason_of_the_end_is_told() {
    let ends = [
        (Some(Reason::Busy), End::Busy),
        (Some(Reason::Missed), End::Missed),
        (Some(Reason::Disconnect), End::Lost),
        (Some(Reason::Hangup), End::HungUp),
        (None, End::HungUp),
    ];
    for (reason, end) in ends {
        let (mut a, _) = talk(true);
        a.update(discarded(reason));
        assert_eq!((a.stage(), a.stops), (Stage::Ended(end), 1));
        assert!(a.asked.is_empty());
    }
    let refusals = [
        ("USER_PRIVACY_RESTRICTED", End::Forbidden),
        ("PARTICIPANT_VERSION_OUTDATED", End::Version),
        ("SOMETHING_NEW", End::Failed),
    ];
    for (error, end) in refusals {
        let mut a = Phone::new();
        a.dial(true);
        a.give_group();
        let (ask, _) = a.request::<phone::RequestCall>();
        a.calls.refused(ask, error, a.now);
        a.run();
        assert_eq!(a.stage(), Stage::Ended(end));
    }
    // Відповіли з телефону.
    let mut b = Phone::new();
    b.update(requested(CALL.0, vec![9; 32]));
    b.update(discarded(Some(Reason::Hangup)));
    assert_eq!(b.stage(), Stage::Ended(End::Elsewhere));
}

#[test]
fn a_version_we_do_not_have_is_told_apart() {
    let mut a = Phone::new();
    let start = |ready: &tl::types::PhoneCall| {
        let group = Group::new(3, &grammers_crypto::dh::TELEGRAM_PRIME, 3).unwrap();
        let secret = || group.secret(&a.arena, &mut OsEntropy, &[]).unwrap();
        let theirs = *secret().public();
        let key: SharedKey = secret().agree(&group, &a.arena, &theirs).unwrap();
        let ours = Ours {
            outgoing: true,
            direct: true,
            camera: true,
        };
        Start::new(key, ready, ours).is_some()
    };
    let good = ready(Vec::new(), 0);
    assert!(start(&good));
    for versions in [vec![], vec!["99.0.0".to_owned(), "11.0.0".to_owned()]] {
        let mut bad = good.clone();
        let tl::enums::PhoneCallProtocol::Protocol(protocol) = &mut bad.protocol;
        protocol.library_versions = versions;
        assert!(!start(&bad));
    }
    for data in ["\0".to_owned(), " ".repeat(32 * 1024 + 1)] {
        let mut bad = good.clone();
        bad.custom_parameters = Some(tl::types::DataJson { data }.into());
        assert!(!start(&bad));
    }
    a.run();
}

#[test]
fn servers_are_only_addresses() {
    let mut ready = ready(Vec::new(), 0);
    let webrtc = |ip: &str, username: &str, port| {
        tl::enums::PhoneConnection::Webrtc(tl::types::PhoneConnectionWebrtc {
            turn: true,
            stun: true,
            id: 1,
            ip: ip.to_owned(),
            ipv6: String::new(),
            port,
            username: username.to_owned(),
            password: "p".to_owned(),
        })
    };
    let long = "u".repeat(256);
    ready.connections = vec![
        webrtc("192.0.2.3", "u", 3478),
        webrtc("evil.example", "u", 3478),
        webrtc("192.0.2.4", "u", 0),
        webrtc("192.0.2.5", "u", 70000),
        webrtc("192.0.2.6", &long, 3478),
    ];
    let count = |ready: &tl::types::PhoneCall| crate::engine::count(&ready.connections);
    // STUN і TURN першого та STUN останнього: у нього завеликий лише логін TURN.
    assert_eq!(count(&ready), 3);
    ready.connections = vec![webrtc("192.0.2.3", "u", 3478); 500];
    assert_eq!(count(&ready), 32);
}

#[test]
fn a_broken_engine_is_noticed() {
    let frame = |kind: u16, body: &[u8]| {
        let mut frame = u32::try_from(body.len()).unwrap().to_le_bytes().to_vec();
        frame.extend(kind.to_le_bytes());
        frame.extend(body);
        frame
    };
    let good = [
        (
            1,
            &b"7.0.0,8.0.0"[..],
            Word::Ready("7.0.0,8.0.0".to_owned()),
        ),
        (2, &[1, 2], Word::Signal(vec![1, 2])),
        (3, &[2], Word::Link(Link::Established)),
        (
            4,
            &[1, 0],
            Word::Remote {
                microphone: true,
                camera: false,
            },
        ),
    ];
    for (kind, body, said) in good {
        let mut bytes = frame(kind, body);
        let whole = bytes.len();
        bytes.push(9);
        assert_eq!(word(&bytes), Ok(Some((said, whole))));
        for cut in 0..whole {
            assert_eq!(word(&bytes[..cut]), Ok(None));
        }
    }
    for (kind, body) in [
        (0, &[][..]),
        (1, &[0xff]),
        (2, &[]),
        (3, &[5]),
        (3, &[]),
        (4, &[1]),
        (4, &[2, 0]),
        (5, &[]),
    ] {
        assert!(word(&frame(kind, body)).is_err(), "{kind} {body:?}");
    }
    assert!(word(&[1, 0, 1, 0, 1, 0]).is_err());
    let order = |order: Order<'_>| order.frame().unwrap();
    assert_eq!(order(Order::Stop), frame(3, &[]));
    assert_eq!(order(Order::Camera(true)), frame(5, &[1]));
    assert_eq!(order(Order::Microphone(false)), frame(4, &[0]));
    assert_eq!(order(Order::Signal(&[7])), frame(2, &[7]));
    assert!(Order::Filter(&[0; 64 * 1024 + 1]).frame().is_none());
}

/// Оновлення, що запізнилось чи прийшло двічі: дзвінка вже немає, і вдруге він не дзвонить.
#[test]
fn a_call_that_is_over_never_rings_again() {
    let mut b = Phone::new();
    b.update(requested(CALL.0, vec![9; 32]));
    b.calls.hang_up(b.now);
    b.run();
    assert_eq!(b.stage(), Stage::Ended(End::HungUp));
    let shown = b.shown.len();
    b.update(requested(CALL.0, vec![9; 32]));
    assert_eq!(b.shown.len(), shown);
    // А новий — дзвонить.
    b.update(requested(CALL.0 + 1, vec![9; 32]));
    assert_eq!(b.stage(), Stage::Incoming);
}
