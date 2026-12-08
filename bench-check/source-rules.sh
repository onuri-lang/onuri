#!/bin/bash
# The source rules of bench-check that a lint does not cover (ADR-0056 decision 6 rule 4;
# security reviews of #267): the crate's forbid list, and no `#[inline]`, `allow(`, generic
# `pub fn`, `unsafe`, wrapping/saturating names or `<<` shift outside comments. Usage:
# source-rules.sh [CRATE_DIR] (default: this script's directory). CI runs it on bench-check,
# and lint-canary.sh on copies with a forbidden form added.
set -u
dir=${1:-$(cd "$(dirname "$0")" && pwd)}
if ! grep -Pzq '#!\[forbid\(\s*unsafe_code,\s*clippy::arithmetic_side_effects,\s*clippy::indexing_slicing,\s*clippy::as_conversions,\s*clippy::float_arithmetic,\s*clippy::disallowed_methods,\s*clippy::disallowed_types,?\s*\)\]' "$dir/src/lib.rs"; then
    echo "source-rules: the crate's forbid list is missing or changed"; exit 1
fi
# `<<` (and `<<=`): a left shift drops high bits without an overflow check; `checked_shl`
# checks only the amount. A checker that needs 2^k uses `checked_pow`.
if grep -rnE '#\[inline|allow\(|pub (const )?fn [A-Za-z0-9_]+<|impl<|: impl |unsafe *[{]|unsafe (fn|impl|extern)|wrapping_|overflowing_|saturating_|unchecked_|Wrapping|Saturating|<<' "$dir/src" | grep -vE '^[^:]+:[0-9]+:\s*//'; then
    echo "source-rules: no #[inline], allow, generic pub fn, unsafe, wrapping/saturating arithmetic or << in a checker crate (ADR-0056 decision 6 rule 4)"
    exit 1
fi
