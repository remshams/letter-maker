# 0003: Make the PDF with Typst inside the program

## Status

Accepted

## Date

2026-12-21

## Context

The usual way to a designed PDF is to print a web page with a browser. Users would
need Chrome or a large download, and the pages depend on its version.

## Decision

Typst is built into the program as a library and makes the PDF. The email and the PDF
are drawn separately from the same blocks of text. The fonts Gelasio and Arimo are
part of the program. They have the same widths as Georgia and Arial, which the email
uses.

## Consequences

The PDF looks the same on every computer and needs no network. Typst makes up most of
the program's size and build time. A change to a layout has to be made twice, in the
email and in the PDF.
