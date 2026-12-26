# Passwords

A document can be protected with a password. Its text, pictures, comments and history are then
encrypted in the file, and nothing opens it but the password. There is no way to recover a forgotten
one.

## Setting one

**Password** is in the More menu and the command palette. A lock in the bar marks a protected
document, and opens the same dialog.

- **Set.** Type the password twice. A meter under the fields says how well it holds: four or more
  unrelated words make a strong one.
- **Change.** Type the current password, then the new one. The old password opens nothing saved
  afterwards.
- **Remove.** Type the current password. The file is saved without protection.

## What is protected

- **In the file.** Every entry is encrypted and its name hidden. How many entries there are and
  roughly how large they are still shows, as does the file's own name.
- **Around the file.** Unsaved work kept for a crash is encrypted under the same password. Copies
  saved as a document keep the password.
- **Not protected.** A copy saved as Word, PDF, web page or Markdown, and anything printed, carries no
  password. The Save a copy card says so.

## Opening

- **On a device.** Letters asks for the password when the file is opened. Older versions of Letters
  say that a newer one wrote the file.
- **On a server.** The server lists a protected document by name and opens it for each sign-in that
  types the password. The password stays on the device: the server is handed the document's key,
  keeps it in guarded memory while that sign-in lasts, and still stores the file encrypted.
- **From the command line.** `letters export` asks in a terminal, or reads the first line of
  `--password-file`.

## On a server

- **Who.** Those who edit the space a document is in set, change and remove its password, from the
  same dialog. Someone the document was only shared with cannot.
- **Others.** Everyone else who has the document open is asked for the new password where they are,
  and keeps what they wrote meanwhile.
- **Moving.** A protected document moved to a server goes with its password, and one brought down
  from a server keeps it.

## How it is encrypted

- **Cipher.** XChaCha20-Poly1305 under a random 256-bit key. A key of that size is not weakened in
  practice by a quantum computer.
- **Password.** Argon2id with 256 MiB of memory and three passes wraps the key, under a random salt.
- **Tampering.** A changed, cut, swapped or rolled back entry does not open.
