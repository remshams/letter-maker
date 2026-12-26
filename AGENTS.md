# AGENTS.md

letter-maker is an agent skill with a Rust command-line program. A user gives an
agent a text and pictures, and gets a designed email, PDF, web page or Markdown
file. The agent chooses the design, the program writes the files and checks that
no word changed.

`skill/` is what the user installs. Agents that write letters read only
`skill/SKILL.md`, so update it in the same change when the commands, the messages
or the files of a job change.

## Users

- Users may not be technical and may never have seen a terminal. They must not have
  to install anything besides the skill.
- The skill must work with Anthropic models, ChatGPT and local models. Don't rely on
  a feature that only one agent has.
- An error or warning is read by an agent, often a small model. Name the file or
  setting and say what to change.

## Design

- Keep the program small and simple. Don't add layers, types or folders just to match
  a pattern.
- The files of a job belong to the user. Handle realistic mistakes in them, but don't
  harden against attacks on local files.
- Split code by feature, such as importing a text or making the PDF. Modules may
  depend on each other, but not in a circle.
- Use the terms from the
  [architecture document](docs/architecture/architecture.md#domain-language) in code,
  docs and messages, and one word for one thing.
- Parse input once, where it enters the program, into a type that holds only valid
  values, such as the layout in `src/config.rs`.
- When modules, dependencies, processes or external systems change, update the
  architecture document in the same change with the `architecture-docs` skill. A test
  compares the module diagram with the code, but nothing checks the other diagrams. Add
  a new dependency to the module diagram only when it is right, not to pass the test.
  The [ADR index](docs/architecture/adr/README.md) records decisions.

## Checks

- Run `git config core.hooksPath .githooks` once per clone. There is no CI: the
  `pre-push` hook runs all checks, so never push with `--no-verify`.
- `scripts/check.sh` runs the fast checks on your files. The hook adds mutation tests
  for changed code. When you change or remove tests, commit them and run
  `scripts/check-commit.sh --all`. It runs the mutation tests for all code and takes a
  few minutes.
- Look at the PDF and the email yourself when a change affects how they look.
- Use `proptest` for a rule that must hold for every text, such as "building an
  import changes no word". When it finds a case, also add a normal test for it.

## Commits

Valid types: `feat`, `fix`, `refactor`, `chore`, `build`, `docs`, `perf`, `test`,
`style`, `revert`. Moving files and formatting may each use one commit, even across
modules.
