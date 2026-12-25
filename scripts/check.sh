#!/bin/sh
# The fast checks, on the files in this checkout.
set -eu
cd "$(dirname "$0")/.."

for tool in machete llvm-cov crap mutants; do
    if ! cargo "$tool" --version >/dev/null 2>&1; then
        echo "cargo-$tool is missing. Install the tools for the checks:" >&2
        echo "  rustup component add clippy rustfmt llvm-tools-preview" >&2
        echo "  cargo install --locked cargo-machete@0.9.2 cargo-llvm-cov@0.9.0 cargo-crap@0.9.0 cargo-mutants@27.1.0" >&2
        exit 1
    fi
done

if ! test "$(wc -w < AGENTS.md)" -lt 500; then
    echo "AGENTS.md must stay under 500 words, because every agent session loads it." >&2
    echo "Put the new rule into a check whose message names the fix, or remove lines that agents don't need." >&2
    exit 1
fi

cargo fmt --check
cargo clippy --quiet --locked --all-targets -- -D warnings
cargo machete
# Runs the tests too.
cargo llvm-cov --quiet --lcov --output-path target/lcov.info
if ! cargo crap --lcov target/lcov.info --summary; then
    cargo crap --lcov target/lcov.info >&2 || true
    echo "Split each function marked with ✗, or test more of it." >&2
    exit 1
fi
