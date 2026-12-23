use std::collections::BTreeMap;

use super::*;

/// Підставний TPM: рівно ті п'ять команд і ті перевірки, на які спираємось.
#[derive(Default)]
struct Fake {
    spaces: BTreeMap<u32, Space>,
    owner: Vec<u8>,
    /// Скільки записів ще пройде.
    writes: Option<u32>,
    /// Скільки індексів уміщається.
    room: Option<usize>,
}

struct Space {
    attributes: u32,
    auth: Vec<u8>,
    data: Vec<u8>,
}

const BAD_AUTH: u32 = 0x9A2;

impl Fake {
    fn obey(&mut self, command: &[u8]) -> Result<(bool, Vec<u8>), u32> {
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
                .sized(&[])
                .u16(u16::try_from(space.data.len()).unwrap());
            let mut body = Command(Vec::new());
            body.sized(&public.0).sized(&[0, 0x0B]);
            return Ok((false, body.0));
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
                assert!(public.sized().unwrap().0.is_empty());
                let data = vec![0xFF; public.u16().unwrap().into()];
                if self.spaces.contains_key(&index) {
                    return Err(RC_NV_DEFINED);
                }
                if self.room.is_some_and(|room| self.spaces.len() >= room) {
                    return Err(RC_NV_SPACE);
                }
                let space = Space {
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

impl Chip for Fake {
    fn run(&mut self, command: &[u8]) -> Result<Vec<u8>, CellsError> {
        let mut answer = Command(Vec::new());
        match self.obey(command) {
            Ok((true, body)) => {
                answer.u16(TAG_SESSIONS).u32(0).u32(0);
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
    assert_eq!(cell(&mut chip, 15), Ok([15; 32]));
    replace(&mut chip, KEY, 3, &[0xAA; 32]).unwrap();
    let all: Vec<_> = (0..16).map(|n| cell(&mut chip, n).unwrap()[0]).collect();
    let mut expected: Vec<u8> = (0..16).collect();
    expected[3] = 0xAA;
    assert_eq!(all, expected);
    assert_eq!(cell(&mut chip, 16), Err(CellsError::Failed));

    destroy(&mut chip, &PLACE).unwrap();
    assert!(chip.spaces.is_empty());
    destroy(&mut chip, &PLACE).unwrap();
}

#[test]
fn a_foreign_index_is_left_alone() {
    let index = handle(&PLACE);
    let ours = ATTRIBUTES | WRITTEN;
    for (attributes, size) in [(ours | 2, CELLS_LEN), (ours, 32)] {
        let mut chip = Fake::default();
        let foreign = Space {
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
    assert_eq!(cell(&mut chip, 15), Ok([15; 32]));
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
    assert!(nv_public(&public).unwrap().is_ours(index));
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
    let cells = TpmCells;
    assert_eq!(cells.read(key, 0, &mut out), Err(CellsError::Gone));
    cells.create(key, &noise()).unwrap();
    let written = cells.write(key, 15, &[0xAB; 32]);
    let read = cells.read(key, 15, &mut out);
    let mut neighbour = [0; 32];
    let beside = cells.read(key, 14, &mut neighbour);
    let destroyed = cells.destroy(&place);
    assert_eq!(
        (written, read, beside, destroyed),
        (Ok(()), Ok(()), Ok(()), Ok(()))
    );
    assert_eq!((out, neighbour), ([0xAB; 32], [14; 32]));
    assert_eq!(cells.read(key, 0, &mut out), Err(CellsError::Gone));
}
