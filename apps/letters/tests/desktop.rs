mod common;

use std::fs;
use std::path::Path;

use common::Scratch;
use letters::desktop;

const ID: &str = "com.sierrasoftworks.Letters";

/// The value of `key` in a desktop entry.
fn value<'a>(entry: &'a str, key: &str) -> &'a str {
    let line = entry.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix('='));
    line.unwrap_or_else(|| panic!("no {key} in {entry}"))
}

#[test]
fn installing_gives_a_desktop_the_launcher_entry_the_file_type_and_the_icons() {
    let scratch = Scratch::new("desktop-install");
    let share = scratch.0.join("share");
    let program = Path::new("/opt/letters/letters");
    // Twice, as a person does after moving the program.
    desktop::install(Path::new("/elsewhere/letters"), &share).unwrap();
    let files = desktop::install(program, &share).unwrap();
    assert!(files.iter().all(|file| file.starts_with(&share) && file.is_file()), "{files:?}");

    let entry = fs::read_to_string(share.join(format!("applications/{ID}.desktop"))).unwrap();
    assert_eq!(value(&entry, "Exec"), "\"/opt/letters/letters\" %f", "it starts the program where it is");
    assert_eq!(value(&entry, "StartupWMClass"), ID, "its windows are known as its own");
    let file_type = fs::read_to_string(share.join(format!("mime/packages/{ID}.xml"))).unwrap();
    let declared = value(&entry, "MimeType").trim_end_matches(';');
    assert!(file_type.contains(&format!("type=\"{declared}\"")) && file_type.contains("*.let"));

    let file_icon = format!("{ID}.document");
    assert!(file_type.contains(&format!("<icon name=\"{file_icon}\"/>")), "the file type names its icon");
    let png = |path: String| fs::read(share.join(&path)).is_ok_and(|bytes| bytes.starts_with(b"\x89PNG"));
    for size in [16, 48, 256, 512] {
        let icons = format!("icons/hicolor/{size}x{size}");
        assert!(png(format!("{icons}/apps/{}.png", value(&entry, "Icon"))), "the app's icon at {size}");
        assert!(png(format!("{icons}/mimetypes/{file_icon}.png")), "a file's icon at {size}");
    }
}

#[test]
fn an_entry_starts_a_program_whatever_its_path_holds() {
    let cases = [
        ("/home/ada/bin/letters", r#""/home/ada/bin/letters" %f"#),
        ("/home/ada/My Apps/letters", r#""/home/ada/My Apps/letters" %f"#),
        ("/home/ada/100%/letters", r#""/home/ada/100%%/letters" %f"#),
        ("/home/ada/$HOME/le\"tters", r#""/home/ada/\\$HOME/le\\"tters" %f"#),
        ("/home/ada/back\\slash/letters", r#""/home/ada/back\\\\slash/letters" %f"#),
    ];
    for (program, exec) in cases {
        assert_eq!(value(&desktop::entry(Path::new(program)), "Exec"), exec, "{program}");
    }
}

#[test]
fn installing_where_nothing_can_be_written_says_so() {
    let scratch = Scratch::new("desktop-refused");
    let share = scratch.0.join("share");
    fs::write(&share, "a file where the folder should be").unwrap();
    assert!(desktop::install(Path::new("/opt/letters/letters"), &share).is_err());
}
