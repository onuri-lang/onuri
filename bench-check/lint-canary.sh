#!/bin/bash
# Proves bench-check's rules fire (security re-reviews of #267): each forbidden form is added,
# as a real contract, to a copy of the crate, and clippy must reject it with the expected lint
# (or, for `source-rules`, source-rules.sh must reject it). The unchanged copy must pass, so a broken harness cannot pass
# vacuously. Run from the repository root; CI runs it.
set -u
src=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export CARGO_TARGET_DIR="$work/target"

copy() {
    rm -rf "$work/c" && mkdir -p "$work/c"
    cp -r "$src/Cargo.toml" "$src/clippy.toml" "$src/src" "$work/c/"
    printf '\n[workspace]\n' >> "$work/c/Cargo.toml"
}

clippy() {
    (cd "$work/c" && cargo clippy --quiet --all-features -- -D warnings 2>&1)
}

copy
if ! out=$(clippy); then
    echo "lint-canary: the unchanged crate fails clippy:"; echo "$out"; exit 1
fi
if ! out=$("$src/source-rules.sh" "$work/c"); then
    echo "lint-canary: the unchanged crate fails source-rules.sh:"; echo "$out"; exit 1
fi

fail=0
# name | expected lint | the checker body over `input: &[u32]` (a sum that must be 1)
while IFS='|' read -r name lint body; do
    [ -z "$name" ] && continue
    copy
    cat >> "$work/c/src/lib.rs" <<RS

/// lint-canary: $name
pub static CANARY: Contract = Contract::new("canary", example::max_output, canary);

fn canary(input: &[u32], _: &[u32]) -> Result<(), Violation> {
    let s = { $body };
    if s == 1 { Ok(()) } else { Err(Violation::new("sum", String::new())) }
}
RS
    if [ "$lint" = source-rules ]; then
        if out=$("$src/source-rules.sh" "$work/c"); then
            echo "lint-canary: FAIL: '$name' passes source-rules.sh"; fail=1
        else
            echo "lint-canary: ok: '$name' rejected by source-rules.sh"
        fi
        continue
    fi
    out=$(clippy)
    if [ $? -eq 0 ]; then
        echo "lint-canary: FAIL: '$name' passes clippy"; fail=1
    elif ! grep -q "$lint" <<< "$out"; then
        echo "lint-canary: FAIL: '$name' is rejected, but not by $lint:"; echo "$out" | head -20; fail=1
    else
        echo "lint-canary: ok: '$name' rejected by $lint"
    fi
done <<'CASES'
wrapping_add|disallowed_methods|input.iter().fold(0u32, |a, x| a.wrapping_add(*x))
overflowing_add|disallowed_methods|input.iter().fold(0u32, |a, x| a.overflowing_add(*x).0)
saturating_add|disallowed_methods|input.iter().fold(0u32, |a, x| a.saturating_add(*x))
u64 wrapping_mul|disallowed_methods|input.iter().fold(1u64, |a, x| a.wrapping_mul(u64::from(*x)))
Wrapping|disallowed_methods|input.iter().map(|&x| std::num::Wrapping(x)).fold(std::num::Wrapping(0u32), |a, x| a + x).0
Saturating|disallowed_methods|input.iter().map(|&x| std::num::Saturating(x)).fold(std::num::Saturating(0u32), |a, x| a + x).0
Wrapping as a type|disallowed_types|{ let w: std::num::Wrapping<u32> = Default::default(); w.0 }
unsafe unchecked_add|unsafe_code|input.iter().fold(0u32, |a, x| unsafe { a.unchecked_add(*x) })
allow under forbid|forbid|{ #[allow(clippy::disallowed_methods)] let v = input.iter().fold(0u32, |a, x| a.wrapping_add(*x)); v }
plain +|arithmetic_side_effects|input.iter().fold(0u32, |a, x| a + x)
shift operator|source-rules|input.first().copied().unwrap_or(0) << 1
checked_shl|disallowed_methods|input.first().copied().unwrap_or(0).checked_shl(1).unwrap_or(0)
rotate_left|disallowed_methods|input.first().copied().unwrap_or(0).rotate_left(1)
from_le_bytes truncation|disallowed_methods|{ let s: u64 = input.iter().map(|&x| u64::from(x)).sum(); let [a, b, c, d, ..] = s.to_le_bytes(); u32::from_le_bytes([a, b, c, d]) }
HashMap|disallowed_types|{ let m: std::collections::HashMap<u32, u32> = std::collections::HashMap::new(); u32::from(m.is_empty()) }
HashSet|disallowed_types|{ let m: std::collections::HashSet<u32> = std::collections::HashSet::new(); u32::from(m.is_empty()) }
float|float_arithmetic|{ let f: f64 = input.iter().map(|&x| f64::from(x)).fold(0.0, |a, x| a + x); u32::from(f > 0.5) }
CASES
exit $fail
