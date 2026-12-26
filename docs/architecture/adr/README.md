# Architecture decision records

A record is one file named `NNNN-kebab-title.md` with the sections Status, Date,
Context, Decision and Consequences. Write one only for a decision that is expensive
to reverse, had a real alternative and would otherwise be undone later. Accepted
records stay as they are. A new decision gets a new record, and both link to each
other.

| Record                                            | Decision                                      | Status             |
| ------------------------------------------------- | --------------------------------------------- | ------------------ |
| [0001](0001-ship-a-skill-with-one-rust-binary.md) | Ship an agent skill with one Rust binary      | Accepted           |
| [0002](0002-fixed-layouts-with-free-artwork.md)   | Fixed layouts, free artwork, own email HTML   | Accepted           |
| [0003](0003-make-the-pdf-with-typst.md)           | Make the PDF with Typst inside the program    | Accepted           |
| [0004](0004-check-every-push-with-a-git-hook.md)  | Check every push with a Git hook, not with CI | Accepted           |
| [0005](0005-test-the-module-diagram.md)           | Test the module diagram against the code      | Superseded by 0006 |
| [0006](0006-check-modules-only-for-circles.md)    | Check modules only for circles                | Superseded by 0007 |
| [0007](0007-test-the-module-diagram-again.md)     | Test the module diagram again                 | Accepted           |
