# Share links

A link opens one document for whoever holds its address, with no sign-in. Links are off until the
server's settings [turn them on](../server/operating.md#switches).

## Making a link

"Share" lists a document's links and makes new ones. Everything but a link's label is fixed once it
is made: another setting is another link.

- **Label.** Who it is for, such as "Accountant". The access log names the link by it.
- **Role.** Reader, commenter or editor.
- **Address.** Shown once, when the link is made. The server keeps only a hash of it.

## Limits

- **Expiry.** A date after which the link stops working.
- **Passphrase.** Asked of whoever opens the link.
- **Download, copy, print.** Each is allowed or withheld. Withholding copy and print is a courtesy,
  since anything shown can be captured. A link without download is handed no file in any format.

## Afterwards

- **Activity.** The Share dialog's Activity tab lists who opened the document and by which link.
- **Revoke.** A revoked link stops at once and stays listed, so the log can still name it.
- **Readers.** A reader's link shows the document as a page to read, with no history and no comments.
  See the [server's notes on links](../server/tailscale.md#share-links) for what each role can reach.
