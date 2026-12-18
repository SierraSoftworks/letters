# Markdown shorthand

Shorthand turns into formatting as it is typed. A rule fires on the character that completes it, and
<kbd>Backspace</kbd> or Undo straight after gives back the characters as typed.

## Blocks

Typed at the start of a paragraph.

| Type | Get |
|---|---|
| `# ` to `#### ` | Heading 1 to Heading 4 |
| `- `, `* ` or `+ ` | Bulleted list |
| `1. ` | Numbered list |
| `[ ] ` or `[x] ` | Task, unticked or ticked. Also after a bullet. |
| `> ` | Quote |
| `---` | Divider |
| ` ```rust ` then <kbd>Enter</kbd> | Code block in that language. A line of ` ``` ` then <kbd>Enter</kbd> leaves it. |

## Inline

| Type | Get |
|---|---|
| `*text*` | Italic |
| `**text**` | Bold |
| `***text***` | Bold and italic |
| `~~text~~` | Strikethrough |
| `` `text` `` | Inline code |
| `[text](address)` | Link |
| A web address, then a space | Link |

Inside code and maths the markers stay as typed.

## Maths and callouts

| Type | Get |
|---|---|
| `$x^2$` | Maths in the line |
| `$$x^2$$` alone in a paragraph | A formula of its own |
| `[!INFO]`, `[!TIP]`, `[!WARNING]`, `[!DANGER]` at the top of a quote | A callout of that type |

- **Money.** `$5` and `$5-$10` stay text, and `\$` is always a dollar sign.
- **Aliases.** GitHub's alert names work too: `[!NOTE]`, `[!IMPORTANT]` and `[!CAUTION]`.
- **Figures.** A label typed at the start of a caption, such as `Figure 1: `, turns the generated
  number on. The word for a figure and its number in the text, such as `Figure 2`, becomes a reference.
