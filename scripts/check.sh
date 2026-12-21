#!/bin/sh
# The fast checks, on the files in this checkout.
set -eu
cd "$(dirname "$0")/.."

cargo fmt --check
cargo clippy --quiet --locked --all-targets -- -D warnings
cargo machete
# Runs the tests too.
cargo llvm-cov --quiet --lcov --output-path target/lcov.info
cargo crap --lcov target/lcov.info --summary
