# 0007: Test the module diagram again

## Status

Accepted. Replaces [0006](0006-check-modules-only-for-circles.md) and returns to the
decision of [0005](0005-test-the-module-diagram.md).

## Date

2026-12-26

## Context

ADR 0006 reduced the test to circles, because the comparison with the module diagram had
found only one leftover import. That left out what the list of dependencies is for: the
user reads its changes in reviews, to see new dependencies and ask about them. Without a
test, a dependency can be missing from the diagram and nobody notices it in the review.

## Decision

The decision of ADR 0005 applies again. The module diagram in the architecture document is
the rule, and a test compares it with the modules that the code uses, including the unit
tests. It fails when a module uses another one without an arrow, when an arrow is not
needed anymore, and when modules depend on each other in a circle.

## Consequences

The consequences of ADR 0005 apply again, including its limits on `super::` and on module
names. A new dependency fails the test until somebody draws the arrow. That is wanted: the
arrow belongs in the diagram only when the dependency is right, and the review shows it.
