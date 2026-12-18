# Installation

Each [release](https://github.com/SierraSoftworks/letters/releases/latest) carries the desktop app for
every system. Letters is not signed with a paid developer certificate, so macOS and Windows ask before
they open it the first time.

## macOS

Open `Letters.dmg` and drag Letters to Applications. The app is universal: Intel and Apple silicon.

- **Open Anyway.** Open Letters, press Done when macOS says it could not verify it, then press
  Open Anyway under System Settings > Privacy & Security.
- **Terminal.** Or remove the quarantine mark, which also helps when macOS calls the app damaged:

  ```sh
  xattr -dr com.apple.quarantine /Applications/Letters.app
  ```

- **After an update.** Each new download is allowed the same way.

## Windows

- **Download.** `letters-x86_64-pc-windows-msvc.exe`.
- **Place.** Run it from a folder of your own, where it can replace itself with newer releases.
- **SmartScreen.** When SmartScreen stops it, press More info, then Run anyway.

## Linux

- **Download.** `letters-x86_64-unknown-linux-gnu` or `letters-aarch64-unknown-linux-gnu`.
- **Install.** Make it executable and put it on your `PATH` as `letters`:

  ```sh
  chmod +x letters-x86_64-unknown-linux-gnu
  mv letters-x86_64-unknown-linux-gnu ~/.local/bin/letters
  ```

- **Desktop entry.** From a checkout of the repository, `./scripts/install-desktop.sh` adds the
  launcher entry, the icons and the `.let` file type.

## Updates

Letters looks for a newer release when it starts.

- **Linux and Windows.** The release is fetched, and a notice offers to restart into it.
- **macOS.** The notice opens the release's page, where the new `Letters.dmg` is downloaded.
- **Turning it off.** `[updates] check = false` in `~/.letters/settings.toml`, or `LETTERS_UPDATES=0`
  in the environment.
