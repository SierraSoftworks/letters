# Sharing

A Letters server shares folders of documents with the people an identity provider names. People edit
the same document together from the desktop app or the browser, and see each other's carets.

<Screenshot name="server" alt="The server's page for a shared space, listing its folders and documents" />

## Connecting

- **Browser.** Open the server's address and sign in. Its pages list spaces, folders and documents,
  and a document opens in the same editor as the desktop's.
- **Desktop.** "Servers" in the command palette signs in to a server through the browser. Its spaces
  then appear in the Open card (`Mod+O`).
- **Offline.** The desktop keeps a copy of each server document it opens under `~/.letters/servers`.
  It can be written in with no server in reach, and merges when there is one.

## Roles

Each role may do all that the one before it may.

| Role | May |
|---|---|
| Reader | Read. |
| Commenter | Read and comment. |
| Editor | Edit, rename and move, and move documents to the trash. |
| Owner | All of that, and move folders to the trash. |

- **By space.** The server's settings give groups a role in each shared space.
- **By document.** "Share" gives a person or a group a role in one document. Whoever edits the
  space a document is kept in says who it is shared with.
- **Own space.** A document in a person's own space is theirs.

## Files on a server

- **Move.** "Rename or move" moves a local document to a server, or between its folders.
- **Import.** Markdown and Word files are imported into a folder from the Open card or the server's
  pages.
- **Trash.** What is thrown away moves to the space's trash, and only the server's owner empties it.

See [Share links](./links.md) for sharing with people who do not sign in.
