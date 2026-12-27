# Installation

Each [release](https://github.com/SierraSoftworks/letters/releases/latest) carries the desktop app for
every system. Letters is not signed with a paid developer certificate, so macOS and Windows ask before
they open it the first time.

## macOS

Open `Letters.dmg` and drag Letters to Applications. The app is for Apple silicon Macs. Intel Macs are
no longer built for: [v0.1.17](https://github.com/SierraSoftworks/letters/releases/tag/v0.1.17) is the last
release that runs on them.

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

Pick whichever suits your system. Each is for x64 (`amd64`, `x86_64`) or ARM64 (`arm64`, `aarch64`).

- **The program itself.** `letters-x86_64-unknown-linux-gnu` or `letters-aarch64-unknown-linux-gnu`.
  Make it executable, put it on your `PATH` as `letters`, and run `letters install` to add it to your
  desktop's launcher, with its icons, as what opens `.let` files. That writes under `~/.local/share`
  and needs no root. Run it again if you move the program. This is the one that updates itself.

  ```sh
  chmod +x letters-x86_64-unknown-linux-gnu
  mv letters-x86_64-unknown-linux-gnu ~/.local/bin/letters
  letters install
  ```

- **Debian and Ubuntu.** `letters_amd64.deb` or `letters_arm64.deb`, for Ubuntu 22.04, Debian 12 and
  newer:

  ```sh
  sudo apt install ./letters_amd64.deb
  ```

- **AppImage.** `Letters-x86_64.AppImage` or `Letters-aarch64.AppImage`. Make it executable and run
  it. `./Letters-x86_64.AppImage install` adds it to the launcher from where it is.
- **Flatpak.** `Letters-x86_64.flatpak` or `Letters-aarch64.flatpak`, which fetches its runtime from
  Flathub. It may read and write your home folder, where your documents are, and nothing else of
  the system. It does not see the system's spelling dictionaries.

  ```sh
  flatpak install --user Letters-x86_64.flatpak
  ```

- **Wayland and X11.** Letters runs on both, and picks Wayland where there is one. It follows the
  desktop's light or dark setting and its window buttons, and under a compositor that frames every
  window itself, such as Hyprland or Sway, it leaves the frame to the compositor.

## Updates

Letters looks for a newer release when it starts.

- **Linux and Windows.** The release is fetched, and a notice offers to restart into it.
- **Linux packages.** A package, an AppImage or a Flatpak is not replaced by Letters. The notice opens
  the release's page, where the newer one is downloaded and installed the same way.
- **macOS.** The notice opens the release's page, where the new `Letters.dmg` is downloaded.
- **Turning it off.** `[updates] check = false` in `~/.letters/settings.toml`, or `LETTERS_UPDATES=0`
  in the environment.
