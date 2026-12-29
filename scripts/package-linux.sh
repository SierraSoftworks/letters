#!/usr/bin/env sh
# Packages the Linux program for those who would sooner install a package than place a file: a Debian
# package, an AppImage and a Flatpak. Each holds the one program and what `scripts/install-desktop.sh`
# tells a desktop about it, and nothing else: the program brings its fonts, and uses the system's Wayland,
# X11 and graphics libraries, which every desktop has.
#
#   scripts/package-linux.sh PROGRAM OUT [deb] [appimage] [flatpak]    (all three unless some are named)
#
# The program must be one this machine runs, since it is asked for its version. Left in OUT:
#   letters_<amd64|arm64>.deb    needs ar, tar and xz
#   Letters-<arch>.AppImage      needs curl, or APPIMAGETOOL and APPIMAGE_RUNTIME naming files already here
#   Letters-<arch>.flatpak       needs flatpak, with the runtime below installed
#
# A package is not replaced by the program inside it: its folder is not the program's to write, so Letters
# points at the release's page when there is a newer one (apps/letters/src/update.rs).
set -eu
umask 022

[ $# -ge 2 ] || { sed -n '2,15p' "$0" >&2; exit 2; }
program=$(realpath "$1")
out=$(mkdir -p "$2" && realpath "$2")
shift 2
[ $# -gt 0 ] || set -- deb appimage flatpak
cd "$(dirname "$0")/.."

id=com.sierrasoftworks.Letters
version=$("$program" --version | sed 's/^letters //')
maintainer=$(sed -n 's/^authors = \["\(.*\)"\]$/\1/p' Cargo.toml)
arch=$(uname -m)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# The runtime a Flatpak of Letters runs in. It has the C library and the graphics drivers, and is asked
# for nothing more. Raise it when Freedesktop retires this one.
FLATPAK_RUNTIME=26.08
# What an AppImage is made with and starts by, as the AppImage project released them. Raise the version
# and the four digests together: GitHub shows each file's digest beside it.
APPIMAGETOOL_VERSION=1.9.1
APPIMAGE_RUNTIME_VERSION=20251108
case $arch in
  x86_64)
    deb_arch=amd64
    appimagetool_sha256=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
    appimage_runtime_sha256=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
    ;;
  aarch64)
    deb_arch=arm64
    appimagetool_sha256=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158
    appimage_runtime_sha256=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444
    ;;
  *)
    echo "package-linux.sh: no packages are made for $arch" >&2
    exit 2
    ;;
esac

# The program and its desktop files under PREFIX of the folder ROOT.
stage() {
  DESTDIR=$1 ./scripts/install-desktop.sh "$2"
  install -Dm755 "$program" "$1$2/bin/letters"
}

# A file fetched to $work under NAME, and refused unless it has the digest it was released with.
fetch() {
  curl --fail --silent --show-error --location --retry 3 --output "$work/$1" "$2"
  echo "$3  $work/$1" | sha256sum --check --quiet
}

deb() {
  root=$work/deb
  stage "$root" /usr
  mkdir "$work/control"
  # The libraries the program opens by name once it runs are the desktop's own, and are recommended
  # so that a desktop is not needed to install it.
  cat >"$work/control/control" <<EOF
Package: letters
Version: $version
Architecture: $deb_arch
Maintainer: $maintainer
Installed-Size: $(du -sk "$root" | cut -f1)
Depends: libc6 (>= 2.35), libgcc-s1
Recommends: libwayland-client0, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxrandr2, libvulkan1, libegl1, xdg-desktop-portal
Section: editors
Priority: optional
Homepage: https://letters.sierrasoftworks.com
Description: Local-first document editor
 Letters is a local-first document editor for macOS, Linux, Windows and
 the browser.
EOF
  tar -C "$work/control" --owner=0 --group=0 --numeric-owner -cJf "$work/control.tar.xz" ./control
  tar -C "$root" --owner=0 --group=0 --numeric-owner -cJf "$work/data.tar.xz" ./usr
  printf '2.0\n' >"$work/debian-binary"
  # A package is these three, in this order.
  rm -f "$out/letters_$deb_arch.deb"
  (cd "$work" && ar rc "$out/letters_$deb_arch.deb" debian-binary control.tar.xz data.tar.xz)
}

appimage() {
  dir=$work/Letters.AppDir
  stage "$dir" /usr
  # What an AppImage is started by, and what a desktop shows of it before it is.
  ln -s usr/bin/letters "$dir/AppRun"
  cp "$dir/usr/share/applications/$id.desktop" "$dir/$id.desktop"
  cp "$dir/usr/share/icons/hicolor/256x256/apps/$id.png" "$dir/$id.png"
  ln -s "$id.png" "$dir/.DirIcon"
  releases=https://github.com/AppImage
  tool=${APPIMAGETOOL-}
  if [ -z "$tool" ]; then
    name=appimagetool-$arch.AppImage
    fetch "$name" "$releases/appimagetool/releases/download/$APPIMAGETOOL_VERSION/$name" "$appimagetool_sha256"
    tool=$work/$name
    chmod +x "$tool"
  fi
  runtime=${APPIMAGE_RUNTIME-}
  if [ -z "$runtime" ]; then
    name=runtime-$arch
    fetch "$name" "$releases/type2-runtime/releases/download/$APPIMAGE_RUNTIME_VERSION/$name" "$appimage_runtime_sha256"
    runtime=$work/$name
  fi
  # The tool is an AppImage itself, and is unpacked to run where nothing can be mounted. Given its
  # runtime, it fetches nothing.
  ARCH=$arch "$tool" --appimage-extract-and-run --no-appstream --runtime-file "$runtime" \
    "$dir" "$out/Letters-$arch.AppImage" >"$work/appimagetool.log" 2>&1 || { cat "$work/appimagetool.log" >&2; exit 1; }
}

flatpak_() {
  build=$work/flatpak
  platform=org.freedesktop.Platform
  # Nothing is compiled, so the runtime stands in for the tools a build would have.
  flatpak build-init "$build" $id $platform $platform $FLATPAK_RUNTIME >/dev/null
  stage "$build/files" ""
  # A window on Wayland or else X11, the GPU, servers and updates, the keyring, and the person's
  # documents wherever they keep them: a document's history and its copies are files beside it. The
  # sound server is for the microphone, once they dictate.
  flatpak build-finish "$build" --command=letters \
    --socket=wayland --socket=fallback-x11 --share=ipc --device=dri --share=network \
    --socket=pulseaudio --filesystem=home --talk-name=org.freedesktop.secrets >/dev/null
  flatpak build-export "$work/repo" "$build" stable >/dev/null
  # Whoever installs the file is told where the runtime comes from.
  flatpak build-bundle "$work/repo" "$out/Letters-$arch.flatpak" $id stable \
    --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo
}

for format in "$@"; do
  case $format in
    deb) deb ;;
    appimage) appimage ;;
    flatpak) flatpak_ ;;
    *)
      echo "package-linux.sh: no format named $format (deb, appimage, flatpak)" >&2
      exit 2
      ;;
  esac
done
ls -l "$out"
