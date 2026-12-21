---
name: letter-maker
description: Makes a designed email, PDF, web page or Markdown file from a text (Word, .txt or .md) and pictures. Use when the user wants to turn a letter, greeting, invitation or announcement into an email or a PDF with artwork, for example a Christmas letter or a spring greeting.
---

# Letter maker

You choose the design. The program in `bin/` writes the files, so never write the email or PDF by hand.

Run `bin/letter-maker` in this skill's folder with its full path. Below it is called `letter-maker`. It needs nothing else installed.

Write to the user in their language and without technical words. They may never have seen a terminal.

## 1. Collect

You need the text file. Ask in one message for what is missing and suggest an answer for each:

- **What to make:** email, PDF, web page, Markdown, or several of them
- **Style:** the occasion and the mood
- **Pictures:** if there are any, whether each one goes into the letter or only shows the style they want. For a picture in the letter, tell the user that they can mark its place in the text, see below.

If the user pastes the text into the chat, save it unchanged as a `.txt` file first. A line like `# Title` becomes a heading, and a first line like `Subject: ...` or `Betreff: ...` becomes the email subject.

**Picture notes.** In Word, `.txt` and `.md` files, a line of its own marks where a picture goes. Inside a sentence it stays normal text:

- `[Picture: cookies.jpg]` or `[Bild: cookies.jpg]` is about two thirds as wide as the text and centered.
- `[Picture: cookies.jpg, small]` sets the size: `small`, `medium`, `full`, or a width up to 536.
- `[Picture: cookies.jpg, small, left]` puts it on the left. Text does not flow around pictures.

The German words `klein`, `mittel`, `groß`, `zentriert` and `links` work too. The file ending can be left out. In Word, the user can also just insert the picture. It keeps its place and size.

## 2. Import

```sh
letter-maker import text.docx photo1.jpg photo2.jpg --job letters/spring-2027
```

Run it from the user's working folder. Each letter needs a new `--job` folder. It then holds:

- `input/`: the original. Never change it.
- `content.md`: the text of the letter
- `images/`: the pictures, also those from the Word file
- `letter.json`: what to make

`import` replaces the picture notes with the pictures, so give it every picture that the text names. It marks the other pictures with "not in the text". If one belongs in the letter, ask the user where, and add it to `content.md`.

Tell the user about every `WARNING`. If a named picture is missing, `build` stops until you add it or remove it from `content.md`. In `.md` files, single line breaks become spaces. Add `\` where lines have to stay apart, for example in the closing.

**Never change the words**, not even to fix a typo. Point out mistakes and ask. You may change formatting in `content.md`: headings with `#`, `**bold**`, `*italic*`, lists, and line breaks with `\` at the end of a line. `build` compares the words with the original and stops if they differ. Set `"allow_text_changes": true` only when the user asked for other words.

A picture in `content.md` looks like this: `![Signature of Anna](images/signature.png "170")`. The quotes hold its size as in the notes, and `centered` if it stands in the middle, for example `"medium centered"`. Centering needs a paragraph of its own. Picture notes only work before the import. Write a description between the `[ ]` of every picture, in the language of the letter. Make sure that a picture with a clear background, such as a signature, can be seen on the `paper` color.

## 3. Fill in letter.json

| Field | Values |
|---|---|
| `subject` | The email subject. Suggest one if it is empty. |
| `language` | A language code, with a hyphen before the country: `de`, `en`, `en-US` |
| `outputs` | Any of `email`, `html`, `pdf`, `markdown` |
| `layout` | `top` (picture above), `top-bottom` (above and below), `side` (picture on the left) |
| `attach_pdf` | `true` attaches the PDF to the email |
| `max_pages` | The PDF text shrinks a little to fit |

## 4. Make the theme

The theme is a `theme/` folder in the job folder. Start from the closest one in this skill's `themes/` folder, `christmas` or `spring`, and copy it. For another occasion, copy one and replace its pictures and colors.

```json
{
  "colors": { "page": "#eef4e6", "paper": "#fffdf6", "text": "#3d4035", "heading": "#b0476a" },
  "font": "serif",
  "images": {
    "top": { "file": "top.svg", "alt": "Blossoming branches above green hills" },
    "bottom": { "file": "photo.jpg", "alt": "Our garden", "ratio": 4.3, "focus": [0.5, 0.8] }
  }
}
```

- `page` is around the letter, `paper` is behind the text. `font` is `serif` or `sans`.
- The layout decides which of `top`, `bottom` and `side` you need.
- `ratio` and `focus` are optional. `ratio` crops a picture to width divided by height. `focus` is the point to keep, from `[0, 0]` top left to `[1, 1]` bottom right.
- Good ratios: `top` 2.3 to 3, `bottom` 4 to 5, `side` 0.2 to 0.3.
- `alt` describes the picture in the language of the letter.

Pictures can come from three places:

1. **The user's pictures.** Copy them into `theme/`. Look at each one before you choose `ratio` and `focus`, so that no face is cut off.
2. **Your own SVG.** Draw `top` at 1280 by 480, `bottom` at 1280 by 280 and `side` at 400 by 1920. Shapes, gradients, opacity, transforms and clip paths work. Scripts and animation do not. Look at the themes in this skill for the level of detail. The lower edge of `top` should fade into the `paper` color, and the background of `bottom` should be the `paper` color.
3. **An image tool**, if you have one.

## 5. Build and look

```sh
letter-maker build letters/spring-2027
```

The files are in `output/`. `letter.html` is made with every email as its preview. If it stops with an `ERROR`, the message says what to change. Fix it and build again.

Then look at the result yourself, the PDF and `letter.html`, if you can open them. Most agents can read the PDF directly or turn it and the web page into pictures. Check that faces are whole, the text is readable, and pictures and text fit together. Fix problems before you show it. Show the user the result and ask what to change.

## 6. Hand over

- `letter.eml` opens as a draft in Outlook for Windows.
- `letter.emltpl` is the same email for Outlook on the Mac.
- `letter.html` is a preview of the email and opens in any browser.
- `letter.pdf` is for printing or attaching.

Remind the user to send the email to themselves first, because mail programs show emails differently.

To reuse a theme, copy the `theme/` folder into the next job.
