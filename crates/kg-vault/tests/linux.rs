//! Сховище на справжніх файлах: створення, розблокування, зміна пароля й `kill -9` посередині.
//!
//! Контейнер — 1 ГіБ, тож тест `#[ignore]`: `cargo test --release -p kg-vault --test linux --
//! --ignored --nocapture`. Каталог — `KG_LIVE_DIR`, інакше тимчасовий.

#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::panic)]

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use kg_crypto::{Argon2Params, KeyKind, MIN_M_KIB, Namespace, OsEntropy};
use kg_platform::PepperKind;
use kg_platform_linux::DataDir;
use kg_secmem::Arena;
use kg_store::FileDevice;
use kg_vault::{ARENA_CAPACITY, LinuxHost, NewPassword, Password, Unlocked, Vault, VaultError};

const CANARY: &str = "KG-VAULT-CANARY-51be";

fn text(n: u64) -> String {
    format!("{CANARY}-password-{n}")
}

fn vault(base: &Path) -> (Vault<LinuxHost>, Arena) {
    let arena = Arena::new(ARENA_CAPACITY).unwrap();
    let host = LinuxHost::new(DataDir::open_in(base).unwrap());
    (Vault::new(host, arena.clone()), arena)
}

fn unlock(
    vault: &mut Vault<LinuxHost>,
    arena: &Arena,
    n: u64,
) -> Result<Unlocked<FileDevice>, VaultError> {
    let checked = vault.check(&Password::new(arena, &text(n))?)?;
    vault.open(checked)
}

/// Міняє пароль за паролем, доки не вб'ють; після кожного — рядок у stdout.
#[test]
#[ignore = "дочірній процес тесту live_kill"]
fn child_changes_passwords() {
    let Some(base) = std::env::var_os("KG_LIVE_CHILD") else {
        return;
    };
    let start: u64 = std::env::var("KG_LIVE_N").unwrap().parse().unwrap();
    let (mut v, arena) = vault(Path::new(&base));
    for n in start.. {
        let mut open = unlock(&mut v, &arena, n).unwrap();
        {
            let (db, keys) = open.parts().unwrap();
            let prefs = Namespace::new(KeyKind::PREFS, 0).unwrap();
            let store = db.namespace(prefs, &keys).unwrap();
            let value = format!("{CANARY}-{n}");
            store
                .put(b"last", value.as_bytes(), &mut OsEntropy)
                .unwrap();
        }
        let current = Password::new(&arena, &text(n)).unwrap();
        let next = NewPassword::new(&arena, &text(n + 1), PepperKind::None).unwrap();
        assert!(v.change_password(&open, &current, &next).unwrap().old_wiped);
        println!("password {}", n + 1);
        open.lock().unwrap();
    }
}

#[test]
#[ignore = "пише 1 ГіБ"]
fn live_kill() {
    let base = std::env::var_os("KG_LIVE_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    let base = base.join(format!("kg-vault-{}", std::process::id()));
    std::fs::create_dir(&base).unwrap();
    let result = std::panic::catch_unwind(|| run(&base));
    std::fs::remove_dir_all(&base).unwrap();
    result.unwrap();
}

fn run(base: &Path) {
    let (mut v, arena) = vault(base);
    let begin = Instant::now();
    let params = Argon2Params::new(MIN_M_KIB, 2, 1).unwrap();
    let first = NewPassword::new(&arena, &text(0), PepperKind::None).unwrap();
    v.create(&first, params, 1, &mut |_| ())
        .unwrap()
        .lock()
        .unwrap();
    println!("create: {:?}", begin.elapsed());
    drop(v);

    let mut n = 0;
    for round in 0..12u64 {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "child_changes_passwords",
                "--nocapture",
            ])
            .env("KG_LIVE_CHILD", base)
            .env("KG_LIVE_N", n.to_string())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let mut seen = String::new();
        for _ in 0..4 + round {
            assert_ne!(out.read_line(&mut seen).unwrap(), 0, "child died early");
        }
        std::thread::sleep(std::time::Duration::from_millis(round * 7));
        child.kill().unwrap();
        child.wait().unwrap();
        out.read_to_string(&mut seen).unwrap();
        // Рядок libtest передує першому нашому, тож шукаємо всередині.
        for line in seen.lines() {
            if let Some((_, rest)) = line.split_once("password ") {
                n = rest.trim().parse().unwrap();
            }
        }

        let (mut v, arena) = vault(base);
        let begin = Instant::now();
        // Дійшов останній названий пароль або наступний: рядок міг не встигнути.
        let open = match unlock(&mut v, &arena, n) {
            Err(VaultError::WrongPassword { .. }) => {
                n += 1;
                unlock(&mut v, &arena, n)
            }
            open => open,
        };
        let open = open.unwrap_or_else(|e| panic!("round {round}, password {n}: {e:?}"));
        println!("round {round}: password {n}, unlock {:?}", begin.elapsed());
        open.database().check_integrity().unwrap();
        open.lock().unwrap();
        let names: Vec<_> = std::fs::read_dir(base.join("kilogram"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 4, "{names:?}");
    }

    let mut file = std::fs::File::open(base.join("kilogram/container")).unwrap();
    let mut tail = Vec::new();
    let mut chunk = vec![0; 1 << 20];
    loop {
        let read = file.read(&mut chunk).unwrap();
        if read == 0 {
            break;
        }
        tail.extend_from_slice(&chunk[..read]);
        let canary = CANARY.as_bytes();
        assert!(!tail.windows(canary.len()).any(|w| w == canary));
        tail.drain(..tail.len() - 64);
    }
}
