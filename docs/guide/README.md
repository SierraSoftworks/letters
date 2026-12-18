# Introduction

Letters is a document editor that keeps each document as a file of your own. The desktop app works
alone. A server is optional, and adds sharing and live editing.

| Part | What it is | Start here |
|---|---|---|
| Desktop app | `letters`, native on macOS, Linux and Windows. | [Installation](./installation.md) |
| Browser editor | The same editor, served by a Letters server. | [Sharing](../sharing/README.md) |
| Server | `letters-server`, hosted by you. | [Server](../server/README.md) |

## Concepts

### Document

- **One file.** A `.let` file holds the text, pictures, comments, style and history of one document.
- **Portable.** Copy it, sync it or mail it. Nothing else is needed to open it.
- **Safe.** A document from elsewhere opens in [safe mode](../documents/safe-mode.md) until trusted.

### History

- **Versions.** Every version is kept in the file, with who wrote it.
- **Merging.** Two copies edited apart merge back into one document.
- **Conflicts.** Where both changed the same words, the two are [reviewed side by side](../documents/reviewing.md).

### Server

- **Spaces.** A server shares folders of `.let` files, called spaces, with the people an identity
  provider names.
- **Roles.** Owner, editor, commenter and reader, by group, by person or by link.
- **Ownership.** The server holds no content of its own. Its folders are plain files.

## Where next

- [Install Letters](./installation.md).
- Learn the [Markdown shorthand](../writing/shorthand.md) and the [keyboard shortcuts](../writing/shortcuts.md).
- [Host a server](../server/README.md) for sharing and live editing.
