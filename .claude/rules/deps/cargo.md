---
paths:
  - "Cargo.toml"
  - "**/Cargo.toml"
  - "Cargo.lock"
  - "fuzz/Cargo.lock"
  - "supply-chain/**"
  - "app/pubspec.yaml"
  - "app/pubspec.lock"
---

# Залежності Rust

Чому так — `AUDIT.md` D26, W5; вердикт на нову залежність — `dep-auditor` (інваріант 11).

## Правила

### 6. Версія — старша за 14 днів

Нова чи оновлена версія крейта в `Cargo.lock` чи `fuzz/Cargo.lock` має бути опублікована щонайменше 14 днів тому: `python3 scripts/check-dep-age.py Cargo.lock fuzz/Cargo.lock`. Довіра публікатору в `cargo vet` приймає реліз одразу, а підмінений реліз зазвичай помічають за дні. Виняток — лише версія, що закриває advisory: рядок у `supply-chain/fresh.toml` з його номером, інакше CI червоний (`AUDIT.md` W12); за 14 днів рядок прибрати. Свіжий реліз без потрібних нам змін — відкотити `cargo update -p <крейт> --precise <версія>`, а `=` у `Cargo.toml` — на ту саму версію.
