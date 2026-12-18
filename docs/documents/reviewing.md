# Reviewing

Comments, history and conflict review all live in the document's file. None of them needs a server.

## Comments

<Screenshot name="comments" alt="The Notes panel listing two comments beside the passages they are about" />

- **Write.** Select a passage and press `Mod+Alt+M`. A comment takes replies, and is typed with the same
  inline shorthand as the page.
- **Read.** Comments show beside the page and in the Notes panel. Putting the caret in a passage opens
  its comment.
- **Step.** `Mod+Alt+Page Down` and `Mod+Alt+Page Up` go to the next and previous note.

## History

<Screenshot name="history" alt="The history of a document, showing what one version changed and who changed it" />

- **Open.** "History" in the command palette lists every version with who wrote it. `←` and `→` step
  through them, and `Esc` returns to the document.
- **Compare.** Each version is shown against the one before it or against the current one, with what
  was added and removed marked.
- **Use.** Name a version, copy a passage out of it, or press "Restore this version". Restoring is a
  new version: nothing is lost.

Two narrower views are in the palette too.

- **History of selection.** The versions that changed the selected passage.
- **Changes since last visit.** What others wrote since the document was last open here.

## Conflicts

Copies of one document that were edited apart merge back together. Edits to different places simply
combine. Where both changed the same words, one version is on the page and the other is held back
until reviewed.

- **Merge.** A bar offers "Merge conflicts" when a sync tool's conflict copy holds edits the document
  lacks. "Merge from file" does the same for any copy picked by hand.
- **Review.** `F8` and `Shift+F8` step through the conflicts. Each shows both versions side by side,
  with who wrote them.
- **Settle.** "Keep this version" keeps what is on the page, and "Use this version" swaps in the other.
