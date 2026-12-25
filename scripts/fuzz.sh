#!/usr/bin/env bash
# Фазить цілі з fuzz/ паралельно: scripts/fuzz.sh [секунд на ціль] [процесів] [частина/частин].
# Частину ціль дістає за своєю назвою, а не за номером: нова ціль не переносить решту, і корпус
# кожної лишається там, де ріс.
# Послідовно кожна нова ціль подовжувала б CI на хвилину (AUDIT.md W7). Код не нуль — ціль упала.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

export FUZZ_SECONDS="${1:-60}"
export FUZZ_TOOLCHAIN="${FUZZ_TOOLCHAIN:-nightly}"
jobs="${2:-4}"
part="${3:-0/1}"

FUZZ_LOGS="$(mktemp -d)"
export FUZZ_LOGS
trap 'rm -rf "$FUZZ_LOGS"' EXIT

fuzz_one() {
    local log="$FUZZ_LOGS/$1.log" input
    if cargo "+$FUZZ_TOOLCHAIN" fuzz run --fuzz-dir fuzz "$1" -- \
        -max_total_time="$FUZZ_SECONDS" -rss_limit_mb=2048 >"$log" 2>&1; then
        echo "ok    $1: $(grep -o 'Done [0-9]* runs.*' "$log" | tail -n 1)"
        return 0
    fi
    # Одним шматком: інакше виводи паралельних цілей змішались би. Вхід, що впав, — дампом.
    {
        echo "FAIL  $1"
        tail -n 60 "$log"
        for input in fuzz/artifacts/"$1"/*; do
            [ -e "$input" ] || continue
            echo "$input"
            od -A x -t x1z "$input" | head -n 64
        done
    } >"$log.fail"
    cat "$log.fail"
    return 1
}
export -f fuzz_one

# Спершу одна збірка на всіх: паралельні `fuzz run` лише чекали б на замок cargo.
cargo "+$FUZZ_TOOLCHAIN" fuzz build --fuzz-dir fuzz
targets="$(cargo "+$FUZZ_TOOLCHAIN" fuzz list --fuzz-dir fuzz)"
mine=
for target in $targets; do
    sum="$(printf %s "$target" | cksum)"
    if [ "$((${sum%% *} % ${part#*/}))" -eq "${part%/*}" ]; then
        mine+="$target"$'\n'
    fi
done
[ -n "$mine" ] || { echo "у fuzz/ немає жодної цілі для частини $part"; exit 1; }
xargs -P "$jobs" -I '{}' bash -c 'fuzz_one "$1"' _ '{}' <<<"${mine%$'\n'}"
