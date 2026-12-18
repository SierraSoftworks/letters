# Import and export

Letters reads Markdown and Word, and writes PDF, Word, Markdown and a single-file web page. The same
converters run in the app, on the server and on the [command line](../guide/command-line.md).

## Import

- **From the app.** Open a `.md` or `.docx` file. A card says what will be brought in, and a new
  document is made beside the original.
- **By the folder.** `letters import --recursive PATH` makes a document beside each file.
- **Kept.** The original file is left alone, and the document keeps its created and modified dates.

## Export

- **From the app.** "Export" or "Save a copy" (`Mod+Shift+S`) picks a format. The card lists what
  the format will simplify before it writes.
- **From the server.** The server writes the same formats for those allowed to download.
- **From the command line.** `letters export --to pdf notes.let`.

## Formats

"Export clean copy" also writes a `.let` without history or comments.

| Format | Read | Write | Notes |
|---|---|---|---|
| Markdown (`.md`) | Yes | Yes | Pictures are brought in on import. |
| Word (`.docx`) | Yes | Yes | Tables, figures, equations and contents are mapped to Word's own. |
| PDF | No | Yes | The pages as Print view shows them. |
| Web page (`.html`) | No | Yes | One self-contained file. |
