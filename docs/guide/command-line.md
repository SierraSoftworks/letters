# Command line

The desktop app is also a command line tool. `letters export` and `letters import` convert documents
without opening a window.

```
letters [FILE]
letters export --to md|html|docx|pdf|clean [OPTIONS] FILE
letters import [OPTIONS] PATH...
```

## Open

- **`letters notes.let`.** Opens the document.
- **`letters`.** Opens a new document.
- **`-V`, `-h`.** Print the version or the usage.

## Export

Writes one document in another format, beside it unless told otherwise.

| Option | Effect |
|---|---|
| `--to FORMAT` | `md`, `html` (one file), `docx` or `pdf`, or `clean` for a `.let` without history or comments. |
| `-o`, `--output PATH` | Where to write, or `-` for standard output. |
| `-f`, `--force` | Replace the output if it is already there. |
| `--password-file PATH` | Read the [password](../documents/passwords.md) of a protected document from the first line of `PATH`. Without it, a terminal is asked. |

```sh
letters export --to pdf -o report.pdf notes.let
```

## Import

Makes a document beside each Markdown or Word file, leaves the original alone and prints one line per
file.

| Option | Effect |
|---|---|
| `-r`, `--recursive` | Look through the folders inside each `PATH` as well. |
| `--pictures-from DIR` | Also bring in the pictures Markdown names in `DIR`. Repeatable. Pictures under a `PATH` come along without it, and any others stay links. |
| `--json` | Print each line as a JSON object. |

```sh
letters import --recursive ~/Documents/notes
```

## Environment

| Variable | Effect |
|---|---|
| `LETTERS_RENDERER=cpu` | Never use the GPU. |
| `LETTERS_RENDERER=gpu` | Use the GPU even when it is a software one. |
| `LETTERS_UPDATES=0` | Do not look for newer releases. |
| `LETTERS_TELEMETRY=0`, `DO_NOT_TRACK=1` | Send no [usage reports](./settings.md#usage-reports). |
