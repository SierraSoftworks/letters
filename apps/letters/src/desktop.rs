//! Telling a Linux desktop about Letters: its entry in the launcher, its icons, and that `.let` files are
//! its own. The release is one program and nothing beside it, so the program carries all of that and
//! writes it out when asked: `letters install`.
//!
//! Everything goes under the person's own data folder, which needs no root and which an update of the
//! program leaves right, since the update keeps the program where it is. `scripts/install-desktop.sh`
//! installs the same files from a checkout, for whoever packages Letters.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::{fs, io};

use crate::app::APP_ID;
use crate::chrome::Host;

const ENTRY: &str = include_str!("../linux/com.sierrasoftworks.Letters.desktop");
const FILE_TYPE: &str = include_str!("../linux/com.sierrasoftworks.Letters.xml");
/// The icon of a `.let` file, as the file type names it. It starts with the app's own name, which is all
/// a Flatpak may give its desktop.
const FILE_ICON: &str = "com.sierrasoftworks.Letters.document";

/// The app's icon and the icon of its files, at one size.
macro_rules! icons {
    ($($size:literal),*) => {
        [$((
            $size,
            include_bytes!(concat!("../../../assets/icons/png/app-", $size, ".png")) as &[u8],
            include_bytes!(concat!("../../../assets/icons/png/file-", $size, ".png")) as &[u8],
        )),*]
    };
}

const ICONS: [(u32, &[u8], &[u8]); 7] = icons!(16, 32, 48, 64, 128, 256, 512);

/// Where a person's own apps tell the desktop about themselves: `$XDG_DATA_HOME`, or `~/.local/share`.
pub fn share(home: &Path) -> PathBuf {
    let set = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|path| path.is_absolute());
    set.unwrap_or_else(|| home.join(".local/share"))
}

/// The desktop entry that starts `program`, wherever it is: nothing needs to be on the `PATH`.
pub fn entry(program: &Path) -> String {
    // Inside the quotes an entry's command escapes these four, and then a backslash and a percent sign
    // are each doubled for the entry itself.
    let mut quoted = String::new();
    for c in program.to_string_lossy().chars() {
        match c {
            '"' | '`' | '$' => quoted.extend(["\\\\", c.encode_utf8(&mut [0; 4])]),
            '\\' => quoted.push_str("\\\\\\\\"),
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    let line = |line: &str| match line.strip_prefix("Exec=letters") {
        Some(arguments) => format!("Exec=\"{quoted}\"{arguments}\n"),
        None => format!("{line}\n"),
    };
    ENTRY.lines().map(line).collect()
}

/// Writes the entry for `program`, the file type and the icons under `share`, over any that were there.
/// Returns the files it wrote.
pub fn install(program: &Path, share: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = vec![
        (share.join(format!("applications/{APP_ID}.desktop")), entry(program).into_bytes()),
        (share.join(format!("mime/packages/{APP_ID}.xml")), FILE_TYPE.as_bytes().to_vec()),
    ];
    for (size, app, file) in ICONS {
        let icons = share.join(format!("icons/hicolor/{size}x{size}"));
        files.push((icons.join(format!("apps/{APP_ID}.png")), app.to_vec()));
        files.push((icons.join(format!("mimetypes/{FILE_ICON}.png")), file.to_vec()));
    }
    for (path, bytes) in &files {
        fs::create_dir_all(path.parent().unwrap_or(share))?;
        fs::write(path, bytes)?;
    }
    Ok(files.into_iter().map(|(path, _)| path).collect())
}

/// Has the desktop read what was written. Each of these tools is the desktop's own, and one that is
/// missing has nothing to be told.
fn refresh(share: &Path) {
    let tools: [(&str, &[&str], &str); 3] = [
        ("update-mime-database", &[], "mime"),
        ("update-desktop-database", &[], "applications"),
        ("gtk-update-icon-cache", &["-q", "-t"], "icons/hicolor"),
    ];
    for (tool, flags, folder) in tools {
        let mut run = Command::new(tool);
        run.args(flags).arg(share.join(folder)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let _ = run.status();
    }
}

/// `letters install`: installs for the person running it, and says where.
pub fn run() -> ExitCode {
    if Host::HERE != Host::Linux {
        eprintln!("letters: only a Linux desktop is told about Letters this way");
        return ExitCode::from(2);
    }
    // An AppImage runs from a folder that is gone when it ends, and says where its own file is.
    let image = std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|image| image.is_absolute());
    let installed = image.map_or_else(std::env::current_exe, Ok).and_then(|program| {
        let share = share(&std::env::home_dir().unwrap_or_default());
        let files = install(&program, &share)?;
        refresh(&share);
        Ok((program, share, files.len()))
    });
    match installed {
        Ok((program, share, files)) => {
            println!("Letters is in the launcher, and .let files open with it.");
            println!("  It starts {}: run this again if you move it.", program.display());
            println!("  {files} files were written under {}.", share.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("letters: {error}");
            ExitCode::FAILURE
        }
    }
}
