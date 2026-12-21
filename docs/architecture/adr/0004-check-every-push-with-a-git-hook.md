# 0004: Check every push with a Git hook, not with CI

## Status

Accepted

## Date

2026-12-21

## Context

Agents write most changes. Passing tests alone do not show that the tests check
anything, so the project also uses CRAP scores and mutation tests. Testing all 591
mutants one after another takes at least ten minutes, because each one builds the
program again. Separate copies of the project do not help when each has to build
Typst first.

## Decision

The `pre-push` hook runs every check on the last commit of each pushed
branch, and there is no CI:

- formatting, clippy, unused dependencies, tests, coverage and CRAP scores
- mutation tests with `cargo mutants`, only for lines that changed since the newest
  commit that passed, or since `main`

The checks run in up to eight copies of the repository under
`~/.cache/letter-maker-checks`. The copies keep their built dependencies, so each
mutant takes about a second. This also keeps mutants out of the working files.

## Consequences

A small change is checked in seconds. All mutants take about two and a half minutes on
a computer with 32 cores. The copies can use more than 20 GB on a disk that does not
share equal blocks. The hook must be turned on in each clone, and `--no-verify` skips
it. It checks only the system it runs on, and commits below the last one are not
checked on their own. Two pushes at the same time wait for each other on Linux, but
not on macOS, which has no `flock`. Weaker tests are not noticed while the code
stays the same, unless somebody runs `scripts/check-commit.sh --all`.

Move the mutation tests to CI when a normal push takes longer than people accept.
