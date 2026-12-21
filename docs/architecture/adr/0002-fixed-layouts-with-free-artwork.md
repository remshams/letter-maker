# 0002: Fixed layouts, free artwork, own email HTML

## Status

Accepted

## Date

2026-12-21

## Context

Letters need different artwork for each occasion. Classic Outlook shows emails with
Word, so most modern HTML breaks there. A model that writes email HTML itself makes
a new mistake each time, and nobody notices until the email arrives. MJML solves the
Outlook problem but needs Node or another library, and does not help with the PDF.

## Decision

The program knows three layouts: `top`, `top-bottom` and `side`. Pictures, colors
and the font family are free and come from a theme. The agent fills in `letter.json`
and `theme.json` and never writes HTML. The program writes the email as nested
tables with inline styles.

## Consequences

Every letter with the same layout works in the same mail programs, so a layout has to
be tested only once. A new layout is a change to the program, in the email and the
PDF. Animation and text that flows around pictures are not possible.
