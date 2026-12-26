# 0006: Check modules only for circles

## Status

Superseded by [0007](0007-test-the-module-diagram-again.md). Replaced
[0005](0005-test-the-module-diagram.md).

## Date

2026-12-25

## Context

The test of ADR 0005 compared every dependency between modules with the module diagram.
In practice it found one leftover import. The real problem was modules that used each
other in a circle. For that result, the test was long, every new dependency failed it
until somebody drew an arrow, and code had to be written so that the test could read it.

## Decision

A test finds the dependencies in the code and fails only when modules depend on each
other in a circle. Unit tests count too. The module diagram is documentation, and no test
compares it with the code.

## Consequences

A new dependency needs no change to pass the checks. The diagram can become outdated, so
whoever changes the dependencies updates it in the same change, and a review has to
notice when that is missing. A dependency in the wrong direction passes as long as it
closes no circle.

The test sees dependencies that the code names with `crate::` or `super::`. A module also
depends on the modules in its folder, because it declares them. So a module in a folder
cannot use the `mod.rs` of that folder. Functions and types in `main.rs` count
as no module, because only `main` should use them.
