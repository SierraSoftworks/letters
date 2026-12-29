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
service = "other"    # Or "openrouter", "openai" or "lmstudio". Left out, Anthropic's Claude.
address = "http://localhost:11434"  # Where the "other" service answers.
model = "qwen4:30b"  # Left out, the most recent Claude Sonnet, or Sol at OpenAI.

[dictation]
enabled = true
corrections = "quick"  # The most recent small model, such as Haiku, or "assistant", the model above.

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

## Dictation

Off until you turn it on under Writing in the Settings dialog. It is in the desktop app, for English, and needs
no AI service.

- **Speak.** Press the microphone under the page, or Right Alt (Right Option on a Mac). Hold the key to dictate
  only while it is down. Right-click the microphone to choose another, or to try it out.
- **Speech model.** Letters asks before it downloads one of 0.7 GB. It hears you on your own computer, and no
  recording leaves it.
- **`corrections`.** Left out, your words stay as they were heard, and nothing is sent. With the writing
  assistant on, the text of each sentence can go to your AI service, where a model puts misheard words right.

## Writing assistant

Off until you turn it on, on each device. The document's history signs what it wrote with the name of the
model, such as Claude, and what it wrote can be taken out again.

- **Ask.** Select a passage and press Ask. A wording it offers goes in only when you choose it.
- **Chat.** The button under the page opens a chat about the whole document. Its changes wait until you approve
  them, one by one. With Auto-Approve on they go straight onto the page. Chats are kept until you close the
  document.
- **AI block.** Type `/ai` on an empty line and say what should go there: text, a table, a drawing or a
  chart. A sparkle beside it marks what AI wrote for everyone who edits the document, and keeps the prompt.
  Rest on it to edit the prompt and generate the block again, or to turn it into plain content.
- **`service`.** Who answers. Claude and OpenAI take an API key of your own, and OpenRouter gives Letters one
  when you sign in there. The system's keychain keeps it. LM Studio needs no key.
- **`address`.** For any other service that works as Anthropic's or OpenAI's API does, such as Ollama,
  llama.cpp or vLLM. Plain `http` is only for this computer and your own network.
- **`model`.** Left out, the most recent Claude Sonnet, or Sol at OpenAI. Of your own models, the one that is
  loaded.
- **What a model can do.** Outside Anthropic a model is first tried with one small edit of a sample text. One
  that cannot use tools only answers about a passage, and one that gets the edit wrong has every change
  approved by you. The drawings, charts and pictures it can make are listed in Settings.
- **In the browser.** The assistant is there on a page of a Letters server, for whoever is signed in to it. The
  server seals your key in a cookie that only it can open, and passes on what you ask. OpenRouter opens in a new
  tab. Models on your own computer are only for the desktop app.
- **What is sent.** Your question, with the passage and the section around it, or for a chat or a block what
  the model looks up in the document. Nothing is sent before you ask, and your comments and the history never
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
