//! `kilogram` — процес ядра. Запускає його користувач; решту процесів запускає він.
#![forbid(unsafe_code)]

/// Текст і ключі проходять через купу ядра, а воно живе й після блокування (`AUDIT.md` S8).
#[global_allocator]
static ALLOC: kg_secmem::ZeroizingAlloc = kg_secmem::ZeroizingAlloc::system();

fn main() -> std::process::ExitCode {
    kg_core::run()
}
