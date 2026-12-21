# 0001: Ship an agent skill with one Rust binary

## Status

Accepted

## Date

2026-12-21

## Context

Users may not be technical. They already talk to an agent, which can be Claude,
ChatGPT or a local model. Our own chat app would need a model, accounts and hosting.
A script in Node or Python would need something installed first.

## Decision

letter-maker is a skill: instructions in Markdown and one program that is built
before it is shipped. The agent talks to the user and decides on the design. The
program does everything that must be exact, such as reading Word files, writing the
outputs and comparing the words. It is written in Rust, because that gives one file
without a runtime.

## Consequences

Each system needs its own build and its own zip file. The program is 26 MB on macOS,
near the 25 MB per file that OpenAI's API documents as the limit for skills. The
instructions have to be clear enough for small models.
