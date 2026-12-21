# Letter maker

An agent skill that turns a text and pictures into a designed email, PDF, web page or Markdown file. The agent talks to the user and chooses the design. A small Rust program writes the files and checks that no word of the text changed.

This is a proof of concept. It was built for Claude Code on macOS, but the skill uses nothing that only Claude has.

## Install

```sh
./package.sh aarch64-apple-darwin   # Mac with Apple chip
./package.sh                        # this computer
```

Unpack `dist/letter-maker-<system>.zip` into the skills folder of the agent, for Claude Code `~/.claude/skills/`. If the program has lost its permission to run, use `chmod +x letter-maker/bin/letter-maker`.

## How it works

- `skill/SKILL.md` tells the agent what to do. `skill/themes/` has two sample themes.
- `import` reads a .docx, .txt or .md file and writes `content.md` and `letter.json` (`src/import/`, `src/original/`).
- A line like `[Picture: cookies.jpg, small]` in the text marks where a picture goes. `import` turns it into a Markdown picture, whose title holds the size and position (`src/text.rs`).
- `build` reads both and the theme, and writes the outputs (`src/build/`).
- `src/text.rs` turns Markdown into blocks. `src/build/email.rs` and `src/build/pdf.rs` draw these blocks. Both know the same three layouts.
- The email is made of tables with inline styles, because classic Outlook uses Word to show it.
- The PDF comes from Typst, which is part of the program. No browser is needed.
- `src/build/check.rs` compares the words with the original in `input/`, which is read again on every build.

## Development

[AGENTS.md](AGENTS.md) explains the setup, the checks and the rules for changes. [docs/architecture](docs/architecture/architecture.md) describes the design.

## Known limits

- Pictures don't move. A GIF shows its first frame.
- Tables in Word files become paragraphs. Footnotes, endnotes, headers, footers, symbols, WordArt, SmartArt and charts are left out with a warning.
- Outlook for Mac can change the colors in dark mode.
- The email uses Georgia or Arial. The PDF uses Gelasio or Arimo, free fonts with the same widths.

## License

The code is under the [MIT license](LICENSE). The fonts in `fonts/` are under the SIL Open Font License.
