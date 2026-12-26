# 0005: Test the module diagram against the code

## Status

Superseded by [0006](0006-check-modules-only-for-circles.md).
[0007](0007-test-the-module-diagram-again.md) returns to this decision.

## Date

2026-12-21

## Context

Agents write most changes and easily add a dependency between modules that nobody
decided on. That happened before: `email`, `pdf` and `images` used each other in a
circle. The program is one crate, so Rust does not stop this. Separate crates would,
but they add files and settings that a program of this size does not need.

## Decision

The module diagram in the architecture document is the rule. A test compares it with the
modules that the code uses, including the unit tests. It fails when a module uses
another one without an arrow, when an arrow is not needed anymore, and when the arrows
form a circle.

## Consequences

A new dependency needs a visible change to the diagram, so it shows up in the review,
and the diagram cannot become outdated. The test only sees dependencies between modules
of this program that the code names with `crate::`, not which module may use an external
library. It refuses paths with `super::`, except `super::*` in unit tests. Every file is a
module, also in a folder, so every module needs a name of its own. Functions and types in
`main.rs` count as no module, because only `main` should use them.

Use separate crates when the program grows so much that one crate is slow to build.
