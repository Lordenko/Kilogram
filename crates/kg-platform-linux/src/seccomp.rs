//! Фільтр syscalls рушія дзвінків (інваріант 10; `ARCHITECTURE.md` §1.10).
//!
//! Рушій розбирає байти співрозмовника кодом на C++, тож виходимо з того, що його колись зламають.
//! Фільтр будує ядро, а ставить сам рушій — після ініціалізації бібліотек і до ключа й першого байта
//! з мережі: фільтр до `execve` мусив би пропускати завантажувач. Зламаному рушієві лишається
//! мережа UDP і кільця звуку та кадрів; файлів, нових процесів, сигналів чужим процесам, інших
//! родин сокетів і нового машинного коду в нього немає.
//!
//! Перелік — з `ctest` рушія (`test/syscalls.py`) і з джерел WebRTC та glibc: у тестовій мережі не
//! буває ні помилок, ні повторів, а перший недоступний порт кличе `getsockopt(SO_ERROR)`. Забутий
//! виклик обриває дзвінок уже в людини, тож сумнівне, але безпечне тут дозволено.

use std::collections::BTreeMap;
use std::fmt;

use libc::c_long;
use seccompiler::{
    BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter,
    SeccompRule, TargetArch,
};

/// Фільтр не склався: помилка в таблицях нижче, а не в даних.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilterError;

impl fmt::Display for FilterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("фільтр системних викликів не склався")
    }
}

impl std::error::Error for FilterError {}

/// «Немає такого виклику» замість кінця процесу: glibc має запасний шлях.
/// - `openat`: число процесорів і режим пам'яті glibc читає з `/sys` і `/proc`, а без них обходиться;
/// - `clone3`: прапорці лежать у пам'яті, фільтр їх не бачить. glibc тоді кличе `clone`, де їх видно.
/// - `sched_setscheduler`: WebRTC просить для потоків звуку реальний час, якого звичайному
///   користувачеві однаково не дають; а чужий pid дав би зламаному рушієві сповільнити ядро
///   Kilogram і з ним — блокування (`AUDIT.md` S91).
const MISSING: [c_long; 3] = [
    libc::SYS_openat,
    libc::SYS_clone3,
    libc::SYS_sched_setscheduler,
];

/// Дозволено з будь-якими аргументами.
const PLAIN: [c_long; 40] = [
    // Пам'ять. `mmap`, `mprotect` — нижче, без нового машинного коду.
    libc::SYS_brk,
    libc::SYS_madvise,
    libc::SYS_mremap,
    libc::SYS_munmap,
    // Потоки й очікування. `restart_syscall` ядро ОС підставляє саме після сну комп'ютера.
    libc::SYS_exit,
    libc::SYS_exit_group,
    libc::SYS_futex,
    libc::SYS_getpid,
    libc::SYS_gettid,
    libc::SYS_restart_syscall,
    libc::SYS_rseq,
    libc::SYS_rt_sigprocmask,
    libc::SYS_sched_get_priority_max,
    libc::SYS_sched_get_priority_min,
    libc::SYS_sched_getaffinity,
    libc::SYS_sched_yield,
    libc::SYS_set_robust_list,
    // Час. Зазвичай без syscall, але не з кожним джерелом часу.
    libc::SYS_clock_getres,
    libc::SYS_clock_gettime,
    libc::SYS_clock_nanosleep,
    libc::SYS_gettimeofday,
    libc::SYS_nanosleep,
    // Уже відкриті дескриптори: канал до ядра, кільця, сокети.
    libc::SYS_close,
    libc::SYS_epoll_ctl,
    libc::SYS_epoll_pwait,
    libc::SYS_epoll_wait,
    libc::SYS_fstat,
    libc::SYS_poll,
    libc::SYS_pread64,
    libc::SYS_read,
    libc::SYS_write,
    // Мережа; родину сокета обмежено нижче.
    libc::SYS_bind,
    libc::SYS_connect,
    libc::SYS_getpeername,
    libc::SYS_getsockname,
    libc::SYS_recvfrom,
    libc::SYS_recvmsg,
    libc::SYS_sendto,
    // Інше.
    libc::SYS_getrandom,
    libc::SYS_getrusage,
];

/// Умова на аргумент: номер, біти, які дивимось, і їхнє значення.
type Check = (u8, u32, u32);

const ALL: u32 = u32::MAX;
const TYPE: u32 = !(bits(libc::SOCK_CLOEXEC) | bits(libc::SOCK_NONBLOCK));
const EXEC: u32 = bits(libc::PROT_EXEC);

/// Новий потік цього ж процесу й нічого більше: ні процесу, ні простору імен.
const THREAD: u32 = bits(libc::CLONE_THREAD | libc::CLONE_VM | libc::CLONE_SIGHAND);
const CLONE: u32 = THREAD
    | bits(libc::CLONE_NEWUSER | libc::CLONE_NEWNS | libc::CLONE_NEWNET | libc::CLONE_NEWPID)
    | bits(libc::CLONE_NEWIPC | libc::CLONE_NEWUTS | libc::CLONE_NEWCGROUP);

/// Дозволено лише з такими аргументами; рядки одного виклику — варіанти.
const GUARDED: [(c_long, &[Check]); 28] = [
    (libc::SYS_mmap, &[(2, EXEC, 0)]),
    (libc::SYS_mprotect, &[(2, EXEC, 0)]),
    (libc::SYS_clone, &[(0, CLONE, THREAD)]),
    (libc::SYS_prctl, &[(0, ALL, bits(libc::PR_SET_NAME))]),
    // TCP тут немає: `kg-calls` серверів TCP рушієві не дає.
    (
        libc::SYS_socket,
        &[
            (0, ALL, bits(libc::AF_INET)),
            (1, TYPE, bits(libc::SOCK_DGRAM)),
        ],
    ),
    (
        libc::SYS_socket,
        &[
            (0, ALL, bits(libc::AF_INET6)),
            (1, TYPE, bits(libc::SOCK_DGRAM)),
        ],
    ),
    // Перелік мережевих інтерфейсів (`getifaddrs`).
    (
        libc::SYS_socket,
        &[
            (0, ALL, bits(libc::AF_NETLINK)),
            (1, TYPE, bits(libc::SOCK_RAW)),
            (2, ALL, bits(libc::NETLINK_ROUTE)),
        ],
    ),
    (libc::SYS_fcntl, &[(1, ALL, bits(libc::F_GETFD))]),
    (libc::SYS_fcntl, &[(1, ALL, bits(libc::F_SETFD))]),
    (libc::SYS_fcntl, &[(1, ALL, bits(libc::F_GETFL))]),
    (libc::SYS_fcntl, &[(1, ALL, bits(libc::F_SETFL))]),
    // Печатки кільця рушій перевіряє перед тим, як його під'єднати.
    (libc::SYS_fcntl, &[(1, ALL, bits(libc::F_GET_SEALS))]),
    (
        libc::SYS_setsockopt,
        &[(1, ALL, SOCKET), (2, ALL, bits(libc::SO_TIMESTAMP))],
    ),
    (
        libc::SYS_setsockopt,
        &[(1, ALL, SOCKET), (2, ALL, bits(libc::SO_RCVBUF))],
    ),
    (
        libc::SYS_setsockopt,
        &[(1, ALL, SOCKET), (2, ALL, bits(libc::SO_SNDBUF))],
    ),
    (
        libc::SYS_setsockopt,
        &[(1, ALL, V4), (2, ALL, bits(libc::IP_TOS))],
    ),
    (
        libc::SYS_setsockopt,
        &[(1, ALL, V4), (2, ALL, bits(libc::IP_RECVTOS))],
    ),
    (
        libc::SYS_setsockopt,
        &[(1, ALL, V4), (2, ALL, bits(libc::IP_MTU_DISCOVER))],
    ),
    (
        libc::SYS_setsockopt,
        &[(1, ALL, V6), (2, ALL, bits(libc::IPV6_TCLASS))],
    ),
    (
        libc::SYS_setsockopt,
        &[(1, ALL, V6), (2, ALL, bits(libc::IPV6_RECVTCLASS))],
    ),
    // Помилка з мережі: WebRTC питає про неї після кожного `EPOLLERR`.
    (
        libc::SYS_getsockopt,
        &[(1, ALL, SOCKET), (2, ALL, bits(libc::SO_ERROR))],
    ),
    (
        libc::SYS_getsockopt,
        &[(1, ALL, SOCKET), (2, ALL, bits(libc::SO_TYPE))],
    ),
    (
        libc::SYS_getsockopt,
        &[(1, ALL, SOCKET), (2, ALL, bits(libc::SO_RCVBUF))],
    ),
    (
        libc::SYS_getsockopt,
        &[(1, ALL, SOCKET), (2, ALL, bits(libc::SO_SNDBUF))],
    ),
    (
        libc::SYS_getsockopt,
        &[(1, ALL, V4), (2, ALL, bits(libc::IP_TOS))],
    ),
    (
        libc::SYS_getsockopt,
        &[(1, ALL, V4), (2, ALL, bits(libc::IP_RECVTOS))],
    ),
    (
        libc::SYS_getsockopt,
        &[(1, ALL, V6), (2, ALL, bits(libc::IPV6_TCLASS))],
    ),
    (
        libc::SYS_getsockopt,
        &[(1, ALL, V6), (2, ALL, bits(libc::IPV6_RECVTCLASS))],
    ),
];

const SOCKET: u32 = bits(libc::SOL_SOCKET);
const V4: u32 = bits(libc::IPPROTO_IP);
const V6: u32 = bits(libc::IPPROTO_IPV6);

/// Той самий набір бітів: ядро ОС читає такі аргументи як 32-бітні.
const fn bits(value: libc::c_int) -> u32 {
    value.cast_unsigned()
}

/// Дві програми BPF для рушія: `[число інструкцій u16 LE][інструкції по 8 байтів]` — двічі, у тому
/// порядку, у якому їх ставити. Діє суворіша з відповідей: перша каже «немає такого виклику», друга
/// вбиває процес за все, чого немає в переліку.
///
/// # Errors
/// [`FilterError`] — таблиці суперечать самі собі.
pub fn call_engine_filter() -> Result<Vec<u8>, FilterError> {
    let mut body = Vec::new();
    for program in programs()? {
        let count = u16::try_from(program.len()).map_err(|_| FilterError)?;
        body.extend(count.to_le_bytes());
        for step in &program {
            body.extend(step.code.to_le_bytes());
            body.extend([step.jt, step.jf]);
            body.extend(step.k.to_le_bytes());
        }
    }
    Ok(body)
}

fn programs() -> Result<[BpfProgram; 2], FilterError> {
    let any = |calls: &[c_long]| -> BTreeMap<i64, Vec<SeccompRule>> {
        calls.iter().map(|call| (*call, Vec::new())).collect()
    };
    let missing = SeccompAction::Errno(bits(libc::ENOSYS));
    let gentle = compile(any(&MISSING), SeccompAction::Allow, missing)?;

    let mut rules = any(&PLAIN);
    rules.extend(any(&MISSING));
    for (call, checks) in GUARDED {
        let conditions: Result<Vec<_>, _> = checks.iter().map(condition).collect();
        let rule = SeccompRule::new(conditions?).map_err(|_| FilterError)?;
        rules.entry(call).or_default().push(rule);
    }
    let strict = compile(rules, SeccompAction::KillProcess, SeccompAction::Allow)?;
    Ok([gentle, strict])
}

fn condition((argument, mask, value): &Check) -> Result<SeccompCondition, FilterError> {
    let same = SeccompCmpOp::MaskedEq((*mask).into());
    let value = (*value).into();
    SeccompCondition::new(*argument, SeccompCmpArgLen::Dword, same, value).map_err(|_| FilterError)
}

fn compile(
    rules: BTreeMap<i64, Vec<SeccompRule>>,
    otherwise: SeccompAction,
    matched: SeccompAction,
) -> Result<BpfProgram, FilterError> {
    let filter = SeccompFilter::new(rules, otherwise, matched, TargetArch::x86_64);
    let program: Result<BpfProgram, _> = filter.map_err(|_| FilterError)?.try_into();
    program.map_err(|_| FilterError)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALLOW: u32 = libc::SECCOMP_RET_ALLOW;
    const KILL: u32 = libc::SECCOMP_RET_KILL_PROCESS;
    const ABSENT: u32 = libc::SECCOMP_RET_ERRNO | libc::ENOSYS as u32;
    const X86_64: u32 = 0xC000_003E;

    /// Що відповість ядро ОС: обидві програми, суворіша відповідь перемагає.
    fn answer_on(arch: u32, call: c_long, args: &[u64]) -> u32 {
        // `struct seccomp_data`: номер, архітектура, адреса, шість аргументів.
        let mut data = u32::try_from(call).unwrap().to_le_bytes().to_vec();
        data.extend(arch.to_le_bytes());
        data.extend([0; 8]);
        (0..6).for_each(|i| data.extend(args.get(i).copied().unwrap_or(0).to_le_bytes()));
        let answers = programs().unwrap().map(|program| run(&program, &data));
        // Менше як число зі знаком — суворіше (`seccomp_run_filters`).
        answers.into_iter().min_by_key(|a| a.cast_signed()).unwrap()
    }

    fn answer(call: c_long, args: &[u64]) -> u32 {
        answer_on(X86_64, call, args)
    }

    /// Класичний BPF — рівно ті інструкції, які дає seccompiler; інша — паніка тесту.
    fn run(program: &BpfProgram, data: &[u8]) -> u32 {
        let (mut at, mut a) = (0_usize, 0_u32);
        loop {
            let step = &program[at];
            at += 1;
            let jump = |yes: bool| usize::from(if yes { step.jt } else { step.jf });
            match step.code {
                0x20 => {
                    let from = step.k as usize;
                    a = u32::from_le_bytes(data[from..from + 4].try_into().unwrap());
                }
                0x54 => a &= step.k,
                0x05 => at += step.k as usize,
                0x15 => at += jump(a == step.k),
                0x25 => at += jump(a > step.k),
                0x35 => at += jump(a >= step.k),
                0x06 => return step.k,
                other => panic!("instruction {other:#x}"),
            }
        }
    }

    #[test]
    fn engine_keeps_what_a_call_needs() {
        for call in PLAIN {
            assert_eq!(answer(call, &[u64::MAX; 6]), ALLOW, "{call}");
        }
        for (call, checks) in GUARDED {
            let mut args = [0; 6];
            for (argument, _, value) in checks {
                args[usize::from(*argument)] = u64::from(*value);
            }
            assert_eq!(answer(call, &args), ALLOW, "{call} {args:?}");
        }
        for call in MISSING {
            assert_eq!(answer(call, &[]), ABSENT, "{call}");
        }
        // Сокет так, як його відкриває WebRTC, і потік так, як його створює glibc.
        assert_eq!(answer(libc::SYS_socket, &[2, 2 | 0o2_000_000, 0]), ALLOW);
        assert_eq!(answer(libc::SYS_clone, &[0x003D_0F00]), ALLOW);
    }

    #[test]
    fn broken_engine_gets_nothing_else() {
        let forbidden = [
            libc::SYS_open,
            libc::SYS_openat2,
            libc::SYS_creat,
            libc::SYS_execve,
            libc::SYS_execveat,
            libc::SYS_fork,
            libc::SYS_vfork,
            libc::SYS_kill,
            libc::SYS_tgkill,
            libc::SYS_pidfd_send_signal,
            libc::SYS_ptrace,
            libc::SYS_process_vm_readv,
            libc::SYS_process_vm_writev,
            libc::SYS_memfd_create,
            libc::SYS_socketpair,
            libc::SYS_sendmsg,
            libc::SYS_listen,
            libc::SYS_accept4,
            libc::SYS_ioctl,
            libc::SYS_io_uring_setup,
            libc::SYS_bpf,
            libc::SYS_unshare,
            libc::SYS_setns,
            libc::SYS_seccomp,
            libc::SYS_pkey_mprotect,
            libc::SYS_shmat,
            libc::SYS_personality,
            libc::SYS_keyctl,
            libc::SYS_add_key,
            libc::SYS_userfaultfd,
            libc::SYS_dup2,
            libc::SYS_pidfd_getfd,
            libc::SYS_readlink,
            libc::SYS_unlink,
        ];
        for call in forbidden {
            assert_eq!(answer(call, &[]), KILL, "{call}");
        }
        let (exec, write) = (libc::PROT_EXEC as u64, libc::PROT_WRITE as u64);
        for call in [libc::SYS_mmap, libc::SYS_mprotect] {
            assert_eq!(answer(call, &[0, 4096, exec | write]), KILL);
        }
        // AF_UNIX, TCP, сирі пакети, інші шини netlink.
        for socket in [
            [1, 1, 0],
            [2, 1, 0],
            [10, 1, 0],
            [2, 3, 1],
            [17, 3, 0],
            [16, 3, 15],
            [16, 2, 0],
        ] {
            assert_eq!(answer(libc::SYS_socket, &socket), KILL, "{socket:?}");
        }
        // Новий процес, простір імен.
        for flags in [0x11, 0x4111, 0x0001_0000, 0x103D_0F00] {
            assert_eq!(answer(libc::SYS_clone, &[flags]), KILL, "{flags:#x}");
        }
        // Дамп пам'яті назад, новий фільтр сокета, дублікат дескриптора.
        assert_eq!(
            answer(libc::SYS_prctl, &[libc::PR_SET_DUMPABLE as u64, 1]),
            KILL
        );
        assert_eq!(
            answer(libc::SYS_setsockopt, &[3, 1, libc::SO_ATTACH_FILTER as u64]),
            KILL
        );
        assert_eq!(answer(libc::SYS_fcntl, &[3, libc::F_DUPFD as u64]), KILL);
        // 32-бітні виклики й x32: номери там інші.
        assert_eq!(answer_on(0x4000_0003, libc::SYS_read, &[]), KILL);
        assert_eq!(answer(libc::SYS_read | 0x4000_0000, &[]), KILL);
    }

    /// Рушій збирається окремо, без Rust: його `ctest` бере фільтр із файла, і той мусить бути цим
    /// самим. Змінили таблиці — `KG_BLESS=1 cargo test -p kg-platform-linux`, потім `ctest` рушія.
    #[test]
    fn engine_tests_use_this_very_filter() {
        let mut text = String::from(
            "# Фільтр seccomp рушія; згенеровано тестом kg-platform-linux/src/seccomp.rs.\n",
        );
        for program in programs().unwrap() {
            text += &format!("{}\n", program.len());
            for step in &program {
                text += &format!("{} {} {} {}\n", step.code, step.jt, step.jf, step.k);
            }
        }
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../third_party/calls/test/filter.txt"
        );
        if std::env::var_os("KG_BLESS").is_some() {
            std::fs::write(path, &text).unwrap();
        }
        assert!(
            std::fs::read_to_string(path).unwrap() == text,
            "outdated: {path}"
        );
    }
}
