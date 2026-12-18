# Safe mode

A document from elsewhere opens in safe mode. It reads and edits as normal, and nothing in it reaches
the network until it is trusted. Trust is kept outside the document, so a file cannot declare itself
trusted.

## What is held back

- **Linked pictures.** A picture kept at a web address is not fetched. Pictures inside the file show
  as usual.
- **Links.** Opening a web or mail link shows its whole address and asks first.
- **Maths.** TeX commands that link or load, such as `\href`, are off.

## Trusting

A bar at the top of the page says the document is in safe mode.

- **Trust this document.** Trusts this one file, wherever it moves.
- **Trust this folder.** Trusts every document in its folder.
- **Made here.** A document made on this machine is trusted from the start.

## Pictures

In a trusted document, a linked picture loads by itself only from a trusted source. Any other is
allowed from its menu.

- **Load image once.** Fetches it this time.
- **Always load images from this host.** Adds the host to the trusted sources.
- **Embed image in the document.** Copies it into the file, so it never needs fetching again.

Fetches are HTTPS only and limited in size and type. Trusted folders and sources are listed, and
removed, in the Trust section of [Settings](../guide/settings.md).
