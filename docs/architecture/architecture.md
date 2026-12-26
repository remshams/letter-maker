# letter-maker architecture

letter-maker is an agent skill with a Rust program
([ADR 0001](adr/0001-ship-a-skill-with-one-rust-binary.md)). The agent talks to the
user and chooses the design. The program reads the text, writes the email, PDF, web
page and Markdown file, and checks that no word changed. The layouts are fixed and the
artwork is free ([ADR 0002](adr/0002-fixed-layouts-with-free-artwork.md)).

## Domain language

- **Letter**: the text with its subject, language, outputs and layout. `letter.json`
  holds everything except the text.
- **Original**: the text file as the user gave it. It stays unchanged in `input/`.
- **Job**: the folder for one letter, with the original, the text, the pictures, the
  theme and the outputs.
- **Import**: the step that turns the original into a job.
- **Build**: the step that writes the outputs of a job.
- **Picture note**: a line such as `[Picture: cookies.jpg, small]` in the original. It
  marks where a picture goes. The import replaces it with the picture.
- **Block**: a part of the text, such as a paragraph, heading or list. The email, web
  page and PDF are drawn from the same blocks.
- **Theme**: the colors, the font family and the artwork of a letter.
- **Layout**: where the artwork stands: `top`, `top-bottom` or `side`.
- **Slot**: one place for artwork in a layout: `top`, `bottom` or `side`.
- **Artwork**: the picture of a slot, with its description and how it is cropped. In
  `theme.json` it is under `images`.
- **Output**: one kind of result: `email`, `html`, `pdf` or `markdown`.
- **Word check**: the comparison of the text with the original. The build stops when a
  word differs, unless the user asked for the change.

## Context

```mermaid
---
title: letter-maker and its surroundings
---
flowchart TD
    user(["User<br>Has a text and pictures"]):::person
    agent(["Agent<br>Follows SKILL.md"]):::person
    program["letter-maker<br>Makes and checks the outputs"]:::system
    job[("Job folder<br>text, pictures, theme, outputs")]:::store
    mail["Mail program<br>Opens the email as a draft"]:::external
    failed["stderr<br>ERROR line, exit 1"]:::error
    user -->|says what they want| agent
    agent -->|runs import and build, reads warnings| program
    agent -->|writes letter.json and theme.json| job
    program -->|reads the job, writes the outputs| job
    user -->|opens letter.eml| mail
    program --x|says what to change| failed
```

The program uses no network and no other program.

## Modules and dependencies

```mermaid
---
title: Modules of the letter-maker program
---
flowchart TD
    main["main<br>src/main.rs<br>Reads the arguments, prints errors"]:::module
    subgraph importing ["Import"]
        import["import<br>src/import/mod.rs<br>Starts a job from the original"]:::module
    end
    subgraph reading ["Original"]
        original["original<br>src/original/mod.rs<br>Reads Word, text and Markdown files"]:::module
        docx["docx<br>src/original/docx.rs<br>Reads Word files"]:::module
    end
    subgraph building ["Build"]
        build["build<br>src/build/mod.rs<br>Writes the outputs of a job"]:::module
        check["check<br>src/build/check.rs<br>Word check, contrast, missing characters, email"]:::module
        email["email<br>src/build/email.rs<br>Draws the email, writes the draft"]:::module
        pdf["pdf<br>src/build/pdf.rs<br>Draws the PDF with Typst"]:::module
        images["images<br>src/build/images.rs<br>Reads, crops and saves pictures"]:::module
        fonts["fonts<br>src/build/fonts.rs<br>Fonts of the PDF and of drawings"]:::module
    end
    config["config<br>src/config.rs<br>letter.json and theme.json"]:::module
    text["text<br>src/text.rs<br>Markdown, blocks and picture notes"]:::module
    main --> import & build
    build --> original & check & email & pdf & images & config & text
    import --> original & config & text
    original --> docx & text
    docx --> text
    check --> config & fonts & text
    email --> config & images & text
    pdf --> config & fonts & images & text
    images --> config & fonts
```

Each feature has a folder in `src/`: `import/` starts a job, `build/` writes its
outputs. Both read the original with `original/`, the import for the first time and
the build again for the word check. `config` and `text` are shared too.

The diagram is the rule. A test in
[`tests/architecture.rs`](../../tests/architecture.rs) compares it with the code and
fails when a module uses one that the diagram does not allow, when an arrow is no longer
needed, and when modules depend on each other in a circle
([ADR 0007](adr/0007-test-the-module-diagram-again.md)).

Typst makes the PDF without a browser
([ADR 0003](adr/0003-make-the-pdf-with-typst.md)).

## Runtime flow

```mermaid
---
title: Importing a Word file with a picture note
---
sequenceDiagram
    actor Agent
    participant Import as import
    participant Original as original
    participant Docx as docx
    participant Text as text
    Agent->>Import: import letter.docx cookies.jpg --job summer
    Import->>Original: read the original
    Original->>Docx: read the Word file
    Docx->>Text: turn picture notes into pictures
    Text-->>Docx: Markdown and warnings
    Docx-->>Original: Markdown, plain words, pictures
    Original-->>Import: Markdown, plain words, subject, pictures
    Import-->>Agent: job folder, word count, warnings
```

```mermaid
---
title: Building an email and a PDF
---
sequenceDiagram
    actor Agent
    participant Build as main and build
    participant Original as original
    participant Check as check
    participant Images as images
    participant Pdf as pdf
    participant Email as email
    Agent->>Build: build summer
    Build->>Original: read the original again
    Original-->>Build: plain words
    Build->>Check: compare the words
    Check-->>Build: changed words
    Build--xAgent: ERROR if a word changed
    Build->>Images: crop and save each picture twice
    Images-->>Build: pictures for the screen and for print
    Build->>Pdf: draw the blocks, smaller if needed
    Pdf-->>Build: PDF and page count
    Build->>Email: draw the blocks as tables
    Email-->>Build: web page and draft
    Build-->>Agent: files and warnings
```

The build reads the original each time, so a changed `content.md` cannot hide a changed
word.

## Commands and exit codes

| Command                                   | Result                                            |
| ----------------------------------------- | ------------------------------------------------- |
| `import <text> [pictures] --job <folder>` | A new job. Stops when the folder holds a letter.  |
| `build <job>`                             | New files in `output/`. The old ones are deleted. |

| Code | Meaning                                                |
| ---- | ------------------------------------------------------ |
| 0    | Done. Lines with `WARNING` may still need attention.   |
| 1    | Stopped. The `ERROR` line on stderr says what to change. |
| 2    | Wrong arguments.                                       |

## Tests and quality gates

Unit tests sit next to the code. Rules that must hold for every text, such as "building
an import changes no word", are property tests with `proptest`. The other tests in
[`tests/`](../../tests) run the program as a user would, except
[`tests/architecture.rs`](../../tests/architecture.rs), which compares the modules in
`src/` with the [module diagram](#modules-and-dependencies)
([ADR 0007](adr/0007-test-the-module-diagram-again.md)), and
[`tests/file_size.rs`](../../tests/file_size.rs), which finds files that are too long:
more than 800 lines without the unit tests, or 1,500 in `tests/`. The `pre-push` hook
checks the last commit of each pushed branch
([ADR 0004](adr/0004-check-every-push-with-a-git-hook.md)):
[`scripts/check.sh`](../../scripts/check.sh) runs rustfmt, clippy, cargo-machete, the
tests with coverage, and the CRAP scores.
[`scripts/check-commit.sh`](../../scripts/check-commit.sh) runs the same on a copy and
adds the mutation tests. A CRAP score above 12 or a missed
mutant stops the push.

## Decisions

The [ADR index](adr/README.md) lists the decisions behind this design.
