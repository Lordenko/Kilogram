use std::collections::BTreeMap;

use super::*;

/// Підставний TPM: рівно ті команди й ті перевірки, на які спираємось.
#[derive(Default)]
pub(super) struct Fake {
    /// Тимчасові ключі: дескриптор і те, з чого його виведено.
    pub(super) keys: BTreeMap<u32, Vec<u8>>,
    /// `TPM_PT_PERMANENT`.
    pub(super) permanent: u32,
    pub(super) spaces: BTreeMap<u32, Space>,
    pub(super) owner: Vec<u8>,
    /// Скільки записів ще пройде.
    pub(super) writes: Option<u32>,
    /// Скільки індексів уміщається.
    pub(super) room: Option<usize>,
}

pub(super) struct Space {
    pub(super) policy: Vec<u8>,
    pub(super) attributes: u32,
    pub(super) auth: Vec<u8>,
    pub(super) data: Vec<u8>,
}

const BAD_AUTH: u32 = 0x9A2;

impl Fake {
    fn obey(&mut self, command: &[u8]) -> Answer {
        let mut c = Fields(command);
        let sessions = c.u16().unwrap() == TAG_SESSIONS;
        assert_eq!(usize::try_from(c.u32().unwrap()), Ok(command.len()));
        let code = c.u32().unwrap();
        if code == NV_READ_PUBLIC {
            assert!(!sessions);
            let index = c.u32().unwrap();
            let space = self.spaces.get(&index).ok_or(0x18B_u32)?;
            let mut public = Command(Vec::new());
            public.u32(index).u16(SHA256).u32(space.attributes);
            public
                .sized(&space.policy)
                .u16(u16::try_from(space.data.len()).unwrap());
            let mut body = Command(Vec::new());
            body.sized(&public.0).sized(&[0, 0x0B]);
            return Ok((false, body.0));
        }
        if let Some(answer) = self.obey_key(code, sessions, &mut c) {
            return answer;
        }
        assert!(sessions);
        let by = c.u32().unwrap();
        let index = if code == NV_DEFINE_SPACE {
            0
        } else {
            c.u32().unwrap()
        };
        let size = c.u32().unwrap();
        let mut session = Fields(c.take(usize::try_from(size).unwrap()).unwrap());
        assert_eq!(session.u32().unwrap(), PASSWORD_SESSION);
        assert!(session.sized().unwrap().0.is_empty());
        assert_eq!(session.take(1).unwrap(), [0]);
        let password = session.sized().unwrap().0;
        if by == OWNER {
            if password != self.owner {
                return Err(BAD_AUTH);
            }
        } else {
            assert_eq!(by, index);
            let space = self.spaces.get(&index).ok_or(0x18B_u32)?;
            if password != space.auth {
                return Err(BAD_AUTH);
            }
        }
        match code {
            NV_DEFINE_SPACE => {
                let auth = c.sized().unwrap().0.to_vec();
                let mut public = c.sized().unwrap();
                let index = public.u32().unwrap();
                assert_eq!(public.u16().unwrap(), SHA256);
                let attributes = public.u32().unwrap();
                let policy = public.sized().unwrap().0.to_vec();
                let data = vec![0xFF; public.u16().unwrap().into()];
                if self.spaces.contains_key(&index) {
                    return Err(RC_NV_DEFINED);
                }
                if self.room.is_some_and(|room| self.spaces.len() >= room) {
                    return Err(RC_NV_SPACE);
                }
                let space = Space {
                    policy,
                    attributes,
                    auth,
                    data,
                };
                self.spaces.insert(index, space);
                Ok((true, Vec::new()))
            }
            NV_UNDEFINE_SPACE => {
                self.spaces.remove(&index).ok_or(0x28B_u32)?;
                Ok((true, Vec::new()))
            }
            NV_WRITE => {
                if let Some(left) = &mut self.writes {
                    // `TPM_RC_NV_RATE`: чип береже свою пам'ять від зносу.
                    *left = left.checked_sub(1).ok_or(0x920_u32)?;
                }
                let data = c.sized().unwrap().0;
                let at = usize::from(c.u16().unwrap());
                let space = self.spaces.get_mut(&index).unwrap();
                let place = space.data.get_mut(at..at + data.len()).ok_or(0x146_u32)?;
                place.copy_from_slice(data);
                space.attributes |= WRITTEN;
                Ok((true, Vec::new()))
            }
            NV_READ => {
                let len = usize::from(c.u16().unwrap());
                let at = usize::from(c.u16().unwrap());
                let space = &self.spaces[&index];
                if space.attributes & WRITTEN == 0 {
                    return Err(RC_NV_UNINITIALIZED);
                }
                let mut body = Command(Vec::new());
                body.sized(space.data.get(at..at + len).ok_or(0x146_u32)?);
                Ok((true, body.0))
            }
            _ => panic!("{code:x}"),
        }
    }
}

/// Відповідь: чи з сесією, дескриптор і тіло.
type Answer = Result<(bool, Vec<u8>), u32>;

impl Fake {
    /// Команди ключа перцю; `None` — це не вони.
    fn obey_key(&mut self, code: u32, sessions: bool, c: &mut Fields<'_>) -> Option<Answer> {
        let session = |c: &mut Fields<'_>| {
            assert!(sessions);
            assert_eq!(c.u32().unwrap(), 9);
            assert_eq!(c.take(9).unwrap(), [0x40, 0, 0, 9, 0, 0, 0, 0, 0]);
        };
        match code {
            key::CREATE_PRIMARY => {
                assert_eq!(c.u32().unwrap(), key::ENDORSEMENT);
                session(c);
                assert_eq!(c.sized().unwrap().0, [0; 4]);
                let mut public = c.sized().unwrap();
                assert_eq!(public.take(8).unwrap(), [0, 8, 0, 11, 0, 4, 4, 0x72]);
                assert_eq!(public.take(6).unwrap(), [0, 0, 0, 5, 0, 11]);
                let unique = public.sized().unwrap().0.to_vec();
                assert_eq!((public.0.len(), c.take(6).unwrap()), (0, [0; 6].as_slice()));
                assert!(c.0.is_empty());
                let handle = 0x8000_0000 + u32::try_from(self.keys.len()).unwrap();
                self.keys.insert(handle, unique);
                Some(Ok((true, handle.to_be_bytes().to_vec())))
            }
            key::HMAC_COMMAND => {
                let key = self.keys[&c.u32().unwrap()].clone();
                session(c);
                let data = c.sized().unwrap().0;
                assert_eq!((c.u16().unwrap(), c.0.len()), (SHA256, 0));
                let mut body = Command(Vec::new());
                body.sized(&toy_hmac(&key, data));
                Some(Ok((true, body.0)))
            }
            key::FLUSH_CONTEXT => {
                assert!(!sessions && self.keys.remove(&c.u32().unwrap()).is_some());
                Some(Ok((false, Vec::new())))
            }
            key::GET_CAPABILITY => {
                let asked = [c.u32().unwrap(), c.u32().unwrap(), c.u32().unwrap()];
                assert!(!sessions);
                if let [1, from, _] = asked {
                    // По одному: більшого за раз чип не обіцяє.
                    let mut left = self.spaces.range(from..).map(|(index, _)| *index);
                    let listed = left.next();
                    let mut body = Command(vec![u8::from(left.next().is_some())]);
                    body.u32(1).u32(u32::from(listed.is_some()));
                    if let Some(index) = listed {
                        body.u32(index);
                    }
                    return Some(Ok((false, body.0)));
                }
                assert_eq!(asked, [6, 0x200, 1]);
                let mut body = Command(vec![0]);
                body.u32(6).u32(1).u32(0x200).u32(self.permanent);
                Some(Ok((false, body.0)))
            }
            _ => None,
        }
    }
}

/// Не HMAC, а лише функція від ключа й даних: справжній перевіряє справжній чип.
fn toy_hmac(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut out = [0; 32];
    for (n, part) in out.chunks_mut(8).enumerate() {
        let mut hasher = std::hash::DefaultHasher::new();
        std::hash::Hash::hash(&(n, key, data), &mut hasher);
        part.copy_from_slice(&std::hash::Hasher::finish(&hasher).to_be_bytes());
    }
    out
}

impl Chip for Fake {
    fn run(&mut self, command: &[u8]) -> Result<Vec<u8>, CellsError> {
        let mut answer = Command(Vec::new());
        match self.obey(command) {
            Ok((true, body)) => {
                answer.u16(TAG_SESSIONS).u32(0).u32(0);
                // Дескриптор стоїть перед довжиною параметрів, а самих параметрів ми не читаємо.
                let made = command.get(6..10) == Some(&key::CREATE_PRIMARY.to_be_bytes());
                let body = if made {
                    answer.0.extend(body);
                    vec![0xEE; 40]
                } else {
                    body
                };
                answer.u32(u32::try_from(body.len()).unwrap());
                answer.0.extend(body);
                // Сесія у відповіді: порожній nonce, властивості, порожній HMAC.
                answer.sized(&[]).byte(1).sized(&[]);
            }
            Ok((false, body)) => {
                answer.u16(TAG_PLAIN).u32(0).u32(0);
                answer.0.extend(body);
            }
            Err(code) => {
                answer.u16(TAG_PLAIN).u32(0).u32(code);
            }
        }
        Ok(answer.finish())
    }
}

/// Остання комірка: їх дев'ять.
const LAST: u8 = 8;
const PLACE: [u8; 32] = [0xC7; 32];
const AUTH: [u8; 32] = [0x11; 32];
const KEY: CellsKey<'_> = CellsKey {
    place: &PLACE,
    auth: &AUTH,
};

fn noise() -> [u8; CELLS_LEN] {
    std::array::from_fn(|n| u8::try_from(n / CELL_LEN).unwrap())
}

fn cell(chip: &mut Fake, n: u8) -> Result<[u8; 32], CellsError> {
    let mut out = [0; 32];
    read(chip, KEY, n, &mut out).map(|()| out)
}

#[test]
fn cells_are_separate_and_replaceable() {
    let mut chip = Fake::default();
    assert_eq!(cell(&mut chip, 0), Err(CellsError::Gone));
    assert_eq!(replace(&mut chip, KEY, 0, &[1; 32]), Err(CellsError::Gone));
    create(&mut chip, KEY, &noise()).unwrap();
    assert_eq!(cell(&mut chip, LAST), Ok([LAST; 32]));
    replace(&mut chip, KEY, 3, &[0xAA; 32]).unwrap();
    let all: Vec<_> = (0..=LAST).map(|n| cell(&mut chip, n).unwrap()[0]).collect();
    let mut expected: Vec<u8> = (0..=LAST).collect();
    expected[3] = 0xAA;
    assert_eq!(all, expected);
    assert_eq!(cell(&mut chip, LAST + 1), Err(CellsError::Failed));

    destroy(&mut chip, &PLACE).unwrap();
    assert!(chip.spaces.is_empty());
    destroy(&mut chip, &PLACE).unwrap();
}

#[test]
fn a_foreign_index_is_left_alone() {
    let index = handle(&PLACE);
    let ours = ATTRIBUTES | WRITTEN;
    let marked = MARK.to_vec();
    for (policy, attributes, size) in [
        (marked.clone(), ours | 2, CELLS_LEN),
        (marked, ours, 32),
        (Vec::new(), ours, CELLS_LEN),
        (vec![7; 32], ours, CELLS_LEN),
    ] {
        let mut chip = Fake::default();
        let foreign = Space {
            policy,
            attributes,
            auth: AUTH.to_vec(),
            data: vec![9; size],
        };
        chip.spaces.insert(index, foreign);
        let foreign = Err(CellsError::Foreign);
        assert_eq!(create(&mut chip, KEY, &noise()), foreign);
        assert_eq!(replace(&mut chip, KEY, 0, &[1; 32]), foreign);
        assert_eq!(destroy(&mut chip, &PLACE), foreign);
        assert_eq!(chip.spaces[&index].data, vec![9; size]);
    }
}

// Сховища, створені до 24/12/2026, тримають удвічі довше місце.
#[test]
fn an_older_longer_place_is_still_ours() {
    let mut chip = Fake::default();
    let old = Space {
        policy: Vec::new(),
        attributes: ATTRIBUTES | WRITTEN,
        auth: AUTH.to_vec(),
        data: vec![7; 512],
    };
    chip.spaces.insert(handle(&PLACE), old);
    assert_eq!(cell(&mut chip, 0), Ok([7; 32]));
    replace(&mut chip, KEY, 0, &[1; 32]).unwrap();
    destroy(&mut chip, &PLACE).unwrap();
    assert!(chip.spaces.is_empty());
}

// Індекс за формою наш, а пароль чужий: інше сховище з тим самим місцем.
#[test]
fn a_wrong_password_changes_nothing() {
    let mut chip = Fake::default();
    create(&mut chip, KEY, &noise()).unwrap();
    let other = CellsKey {
        place: &PLACE,
        auth: &[0x22; 32],
    };
    let mut out = [0; 32];
    assert_eq!(read(&mut chip, other, 0, &mut out), Err(CellsError::Failed));
    assert_eq!(
        replace(&mut chip, other, 0, &[1; 32]),
        Err(CellsError::Failed)
    );
    assert_eq!(create(&mut chip, other, &noise()), Err(CellsError::Foreign));
    assert_eq!(cell(&mut chip, 0), Ok([0; 32]));
}

#[test]
fn an_interrupted_creation_is_finished_later() {
    let mut chip = Fake {
        writes: Some(1),
        ..Fake::default()
    };
    assert_eq!(create(&mut chip, KEY, &noise()), Err(CellsError::Failed));
    chip.writes = None;
    create(&mut chip, KEY, &noise()).unwrap();
    assert_eq!(cell(&mut chip, LAST), Ok([LAST; 32]));
}

#[test]
fn an_owner_password_means_no_cells() {
    let mut chip = Fake {
        owner: b"set".to_vec(),
        ..Fake::default()
    };
    assert_eq!(create(&mut chip, KEY, &noise()), Err(CellsError::Failed));
    assert!(chip.spaces.is_empty());
}

// AMD fTPM на ПК розробника вміщує рівно одне таке місце (AUDIT.md P18).
#[test]
fn a_full_chip_says_so() {
    let mut chip = Fake {
        room: Some(1),
        ..Fake::default()
    };
    create(&mut chip, KEY, &noise()).unwrap();
    let place = [0xC8; 32];
    let second = CellsKey {
        place: &place,
        auth: &AUTH,
    };
    assert_eq!(create(&mut chip, second, &noise()), Err(CellsError::Full));
    destroy(&mut chip, &PLACE).unwrap();
    create(&mut chip, second, &noise()).unwrap();
}

#[test]
fn a_broken_answer_is_an_error() {
    let mut chip = Fake::default();
    create(&mut chip, KEY, &noise()).unwrap();
    let index = handle(&PLACE);
    let public = chip
        .run(&Command::new(NV_READ_PUBLIC, &[index], None).finish())
        .unwrap();
    assert!(nv_public(&public).unwrap().is_ours(index, CELLS_LEN));
    for len in 0..public.len() {
        assert_eq!(nv_public(&public[..len]), Err(TpmError::Malformed));
    }
    let mut read = Command::new(NV_READ, &[index, index], Some(&AUTH));
    read.u16(32).u16(0);
    let data = chip.run(&read.finish()).unwrap();
    let mut out = [0; 32];
    nv_data(&data, &mut out).unwrap();
    for len in 0..data.len() {
        assert_eq!(nv_data(&data[..len], &mut out), Err(TpmError::Malformed));
    }
    assert_eq!(nv_data(&data, &mut [0; 31]), Err(TpmError::Malformed));
}

#[test]
fn handles_stay_with_the_owner_range() {
    for place in [[0; 32], [0xFF; 32], PLACE] {
        assert!((0x0180_0000..=0x01BF_FFFF).contains(&handle(&place)));
    }
}

// Справжній чип: `cargo test -p kg-platform-linux -- --ignored the_real_chip`. Місце випадкове, а
// зайняте чужим не чіпається; після тесту індексу немає.
#[test]
#[ignore = "потрібен TPM і група tss"]
fn the_real_chip() {
    let mut random = File::open("/dev/urandom").unwrap();
    let (mut place, mut auth) = ([0; 32], [0; 32]);
    random.read_exact(&mut place).unwrap();
    random.read_exact(&mut auth).unwrap();
    let key = CellsKey {
        place: &place,
        auth: &auth,
    };
    let mut out = [0; 32];
    let cells = TpmCells::default();
    assert_eq!(cells.read(key, 0, &mut out), Err(CellsError::Gone));
    cells.create(key, &noise()).unwrap();
    let written = cells.write(key, LAST, &[0xAB; 32]);
    let read = cells.read(key, LAST, &mut out);
    let mut neighbour = [0; 32];
    let beside = cells.read(key, LAST - 1, &mut neighbour);
    let destroyed = cells.destroy(&place);
    assert_eq!(
        (written, read, beside, destroyed),
        (Ok(()), Ok(()), Ok(()), Ok(()))
    );
    assert_eq!((out, neighbour), ([0xAB; 32], [LAST - 1; 32]));
    assert_eq!(cells.read(key, 0, &mut out), Err(CellsError::Gone));
}

impl Chip for std::os::unix::net::UnixStream {
    fn run(&mut self, command: &[u8]) -> Result<Vec<u8>, CellsError> {
        self.write_all(command).unwrap();
        let mut answer = vec![0; 10];
        self.read_exact(&mut answer).unwrap();
        let size = u32::from_be_bytes(answer[2..6].try_into().unwrap());
        answer.resize(usize::try_from(size).unwrap(), 0);
        self.read_exact(&mut answer[10..]).unwrap();
        Ok(answer)
    }
}

// Програмний TPM із тим самим кодом TCG, що й у справжніх чипах, а не наша уява про них
// (PIPELINE.md): `KG_SWTPM=<сокет> cargo test -p kg-platform-linux -- --ignored the_emulated_chip`.
#[test]
#[ignore = "потрібен swtpm"]
fn the_emulated_chip() {
    let path = std::env::var_os("KG_SWTPM").unwrap();
    let mut chip = std::os::unix::net::UnixStream::connect(path).unwrap();
    key::tests::life_of_a_key(&mut chip);

    let (mut out, last) = ([0; 32], [0xAB; 32]);
    assert_eq!(read(&mut chip, KEY, 0, &mut out), Err(CellsError::Gone));
    create(&mut chip, KEY, &noise()).unwrap();
    replace(&mut chip, KEY, LAST, &last).unwrap();
    read(&mut chip, KEY, LAST, &mut out).unwrap();
    assert_eq!(out, last);
    read(&mut chip, KEY, LAST - 1, &mut out).unwrap();
    assert_eq!(out, [LAST - 1; 32]);
    let stranger = CellsKey {
        place: &PLACE,
        auth: &[0x22; 32],
    };
    let refused = read(&mut chip, stranger, 0, &mut out);
    assert_eq!(refused, Err(CellsError::Failed));
    assert_eq!(key::tests::count(&mut chip), 1);
    destroy(&mut chip, &PLACE).unwrap();
    assert_eq!(key::tests::count(&mut chip), 0);
}
