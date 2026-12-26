# The .let file

A document is one `.let` file: a zip of JSON, pictures and history. It is whole by itself, so any
folder, sync service or backup tool can carry it.

## Contents

| Entry | Holds |
|---|---|
| `manifest.json` | What the file is, and the hash of each entry. |
| `document.json` | The document's blocks and text. |
| `style.json` | Fonts, sizes, colours and spacing. |
| `notes.json` | Comments and their replies. |
| `assets/` | Pictures, named by content hash. |
| `history/` | Every version. A file without it is still a complete document. |

## Saving

- **Save.** `Mod+S` writes the file. A new document is named from its first Heading 1.
- **Whole files.** A save replaces the file in one step, so a sync tool never sees half of one.
- **Crash journal.** What is typed goes into a journal on your own machine a moment later. After a
  crash, the document opens again with its unsaved work.

## Copies

- **Conflict copies.** When a sync tool leaves a conflict copy beside a document, Letters offers to
  merge it back in. See [Reviewing](./reviewing.md#conflicts).
- **Copied by hand.** A file copied by hand becomes a document of its own once it is first written in.
- **Clean copy.** "Export clean copy" writes a `.let` without history or comments, for sending on.

## Protection

A document can be encrypted under a password: see [Passwords](./passwords.md).

## Places

| Path | Holds |
|---|---|
| `~/.letters/settings.toml` | [Settings](../guide/settings.md) and what is trusted. |
| `~/.letters/dictionary.txt` | Words added to the dictionary. |
| `~/.letters/style.json` | The default style of new documents. |
