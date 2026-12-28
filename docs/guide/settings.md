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

[assistant]
enabled = true       # Left out, the writing assistant is off.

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

## Writing assistant

Off until you turn it on, in the desktop app. The document's history says what Claude wrote, and what it wrote
can be taken out again.

- **Ask.** Select a passage and press Ask. A wording it offers goes in only when you choose it.
- **Chat.** The button under the page opens a chat about the whole document. Its changes wait until you approve
  them, one by one. With Auto-Approve on they go straight onto the page. Chats are kept until you close the
  document.
- **AI block.** Type `/ai` on an empty line and say what should go there: text, a table, a drawing or a
  chart. A sparkle beside it marks what Claude wrote for everyone who edits the document, and keeps the prompt.
  Rest on it to edit the prompt and generate the block again, or to turn it into plain content.
- **Key.** It uses your own Anthropic API key, which the system's keychain keeps.
- **`model`.** Left out, the most recent Sonnet your key can use.
- **What is sent.** Your question, with the passage and the section around it, or for a chat or a block what
  Claude looks up in the document. Nothing is sent before you ask, and your comments and the history never
  are. In a document with a password it stays off until you turn it on there. The owner of a server can turn
  it off for every document kept on it.

## Usage reports

Release builds of the desktop app tell `analytics.sierrasoftworks.com` which features are used and how
long sessions last.

- **Sent.** Page and event names from a closed list, the version, the system's kind, its language and
  time zone, and a random number that lasts one run.
- **Never sent.** Nothing of a document or of a person, and no errors.
- **Turning it off.** The switch in Settings, `[telemetry] enabled = false`, or `LETTERS_TELEMETRY=0` or
  `DO_NOT_TRACK=1` in the environment.
