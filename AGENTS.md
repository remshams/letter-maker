# AGENTS.md

letter-maker is an agent skill with a Rust command-line program. A user gives an
agent a text and pictures, and gets a designed email, PDF, web page or Markdown
file. The agent chooses the design, the program writes the files and checks that
no word changed.

`skill/` is what the user installs. Agents that write letters read only
`skill/SKILL.md`, so update it in the same change when the commands, the messages
or the files of a job change.

## Architecture documentation

Start with [the architecture document](docs/architecture/architecture.md). Use the
`architecture-docs` skill to change it, and update it in the same change when
modules, dependencies, processes or external systems change. The
[ADR index](docs/architecture/adr/README.md) records decisions.

## Domain language

- Use the terms from the
  [architecture document](docs/architecture/architecture.md#domain-language) in
  code, docs, messages and conversation, and one word for one thing.
- Organize code by feature, such as importing a text or making the PDF. Code that
  several features share stays in shared modules.
- A module may only use the ones that the
  [module diagram](docs/architecture/architecture.md#modules-and-dependencies) allows. A
  test checks it. When it fails, first look for a better place for the code, and change
  the diagram only when the dependency is right.
- Parse input once, where it enters the program, into a type that holds only valid
  values. Give a closed set of values its own type. The layout in
  `src/config.rs` is an example.
- Don't add entities, repositories, domain events, mapping layers or folders just
  to match a pattern. Keeping the program small wins.

## Users

- Users may not be technical and may never have seen a terminal. They must not have
  to install anything besides the skill.
- The skill must work with Anthropic models, ChatGPT and local models. Don't rely on
  a feature that only one agent has.
- An error or warning is read by an agent, often a small model. Name the file or
  setting and say what to change.

## Development

Keep the program small and simple. The files of a job belong to the user, so handle
realistic mistakes in them, but don't harden against attacks on local files.

Turn on the Git hooks once per clone. `pre-commit` checks the formatting of your
files, and `pre-push` runs all checks:

```sh
git config core.hooksPath .githooks
```

The hooks need these tools:

```sh
rustup component add clippy rustfmt llvm-tools-preview
cargo install --locked cargo-machete@0.9.2 cargo-llvm-cov@0.9.0 cargo-crap@0.9.0 cargo-mutants@27.1.0
```

## Checks

- `scripts/check.sh` runs the fast checks on your files: formatting, clippy, unused
  dependencies, tests, coverage and CRAP scores. Run it before you hand off a change.
- `scripts/check-commit.sh` also runs mutation tests for the lines that a commit
  changes. The `pre-push` hook runs it for the last commit of each pushed branch. The
  first run on a machine takes a few minutes, later ones a few seconds for a small
  change. Without `origin/main` it skips the mutation tests and says so.
- `scripts/check-commit.sh --all` runs the mutation tests for all code. That takes
  about three minutes with 32 cores, and longer with fewer. Run it when you change or
  remove tests, because the hook only looks at changed code.
- A CRAP score above 6 or a missed mutant stops the push. Split the function or add a
  test. Skip a mutant in `.cargo/mutants.toml` only when no test can notice it, and say
  why.
- Never push with `--no-verify`. There is no other CI.
- Look at the PDF and the email yourself when a change affects how they look.

## Tests

- Unit tests sit next to the code.
- End-to-end tests run the program as a user would and check only its output and
  files. They don't call its internal functions.
- `tests/architecture.rs` compares the modules in `src/` with the module diagram.
- Use `proptest` for a rule that must hold for every text, such as "building an
  import changes no word". Commit the files it saves in `proptest-regressions/`, and
  add a normal test for the case it found.

## Commits

- Use Conventional Commits with the module in PascalCase, for example
  `feat(Import): ...`. Valid types: `feat`, `fix`, `refactor`, `chore`, `build`,
  `docs`, `perf`, `test`, `style`, `revert`.
- Put changes to different modules into separate commits. Moving files and
  formatting may each use one commit.
