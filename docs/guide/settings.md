# Settings

What a person sets for themselves is kept in `~/.letters/settings.toml`. The Settings dialog
(<kbd>Ctrl</kbd>+<kbd>,</kbd>, or <kbd>Cmd</kbd>+<kbd>,</kbd> on macOS) writes the same file, and leaves
alone whatever else it holds.

```toml
[appearance]
theme = "dark"       # or "light". Left out, the window follows the system.
accent = "#1f8a5b"
zoom = 150           # The page's size while it is edited, in percent.
page_width = "wide"  # or "full". Left out, the page is as wide as its paper's text.
stats = false        # Keeps the writing stats off the page. Left out, they show.

[writer]
name = "Ada Lovelace"
language = "en-GB"

[updates]
check = false

[telemetry]
enabled = false
```

## Appearance

- **`theme`.** `light` or `dark`. Left out, the window follows the system.
- **`accent`.** The colour of selections and controls, as `#rrggbb`.
- **`zoom`, `page_width`.** The size and width of the page while it is edited. Neither changes the
  document or how it prints.
- **`stats`.** `false` hides the writing stats: the word count and reading time at the edge of the window
  while you edit. Hover over them for characters, sentences, paragraphs and speaking time.

## Writer

- **`name`.** Signs your edits in each document's history.
- **`language`.** The language new documents are written in, as a tag such as `en-GB`.
- **Trust and dictionary.** The Settings dialog also lists the folders and sources that are
  [trusted](../documents/safe-mode.md), and the words added to the dictionary.

## Usage reports

Release builds of the desktop app tell `analytics.sierrasoftworks.com` which features are used and how
long sessions last.

- **Sent.** Page and event names from a closed list, the version, the system's kind, its language and
  time zone, and a random number that lasts one run.
- **Never sent.** Nothing of a document or of a person, and no errors.
- **Turning it off.** The switch in Settings, `[telemetry] enabled = false`, or `LETTERS_TELEMETRY=0` or
  `DO_NOT_TRACK=1` in the environment.
