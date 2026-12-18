//! What the desktop expects of a window, now that Letters draws all of it.
//!
//! On macOS the system keeps its traffic lights, so there is nothing to ask. On Linux the window buttons are
//! the bar's own, and they follow the desktop's `button-layout` setting: which buttons, in what order, on
//! which side. On Windows they are the bar's own too, always the three at its end, and the system keeps
//! the window's border and shadow. Whether things may move is the desktop's to say too.

use letters_frame::Lights;
use letters_ui::{Chrome, Frame, WindowButton};

/// Room the bar leaves for the three lights macOS draws over its start.
const LIGHTS: f32 = 78.0;
/// The same in a unified title bar, whose lights stand 13 pt further from the window's edge, until the
/// lights were seen.
const LIGHTS_UNIFIED: f32 = 91.0;
/// The room between the last light and what the bar shows first.
const AFTER_LIGHTS: f32 = 19.0;

/// Whose rules a window's frame follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Host {
    /// The system keeps its lights and its frame, and the bar is the title bar under them.
    Mac,
    /// Wayland and X11, where Letters draws the frame and the window's buttons.
    Linux,
    /// Windows, where the system keeps the border and the shadow and Letters draws the bar and its buttons.
    Windows,
    /// Anywhere else the system frames and titles the window as it does any other.
    Other,
}

impl Host {
    /// The desktop this build runs on.
    pub const HERE: Self = if cfg!(target_os = "macos") {
        Self::Mac
    } else if cfg!(windows) {
        Self::Windows
    } else if cfg!(all(unix, not(target_os = "android"), not(target_os = "ios"))) {
        Self::Linux
    } else {
        Self::Other
    };

    /// What the desktop expects of a window's frame and bar. A window that is maximised or full screen
    /// has no edge of its own to show or to be resized by. `bar` is the height of the title bar where the
    /// system made it a unified one, and `lights` is where its lights were last seen to stand. The bar
    /// is centred on their line, since the system does not always centre them in its own title bar, and
    /// until they were seen it fills the title bar.
    pub fn chrome(
        self,
        buttons: &Buttons,
        maximized: bool,
        full_screen: bool,
        bar: Option<f32>,
        lights: Option<Lights>,
    ) -> Chrome {
        match self {
            Self::Other => Chrome::default(),
            Self::Mac => {
                // The lights of a plain title bar stand too high for any bar to be centred on.
                let lights = lights.filter(|_| bar.is_some());
                let inset_start = match (bar, lights) {
                    // A full screen window has no lights to leave room for.
                    _ if full_screen => 0.0,
                    (_, Some(lights)) => lights.end + AFTER_LIGHTS,
                    (Some(_), None) => LIGHTS_UNIFIED,
                    (None, None) => LIGHTS,
                };
                let bar_height = lights.map(|lights| 2.0 * lights.centre).or(bar);
                Chrome { frame: Frame::Unified, inset_start, bar_height, maximized, ..Chrome::default() }
            }
            Self::Linux | Self::Windows => {
                let floating = if self == Self::Windows { Frame::Bordered } else { Frame::Floating };
                Chrome {
                    buttons: buttons.order.iter().map(|button| button.shown()).collect(),
                    buttons_at_start: buttons.at_start,
                    frame: if maximized || full_screen { Frame::Filled } else { floating },
                    maximized,
                    ..Chrome::default()
                }
            }
        }
    }
}

/// The chrome of a window the desktop frames itself, as a tiling compositor does every window it shows:
/// there is no frame of Letters' own to draw round it, floating or not. The bar stays its title bar.
pub fn framed_by_desktop(chrome: Chrome) -> Chrome {
    let frame = if chrome.frame == Frame::Floating { Frame::Filled } else { chrome.frame };
    Chrome { frame, ..chrome }
}

/// A button a window's frame carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Minimise,
    Maximise,
    Close,
}

impl Button {
    fn shown(self) -> WindowButton {
        match self {
            Self::Minimise => WindowButton::Minimise,
            Self::Maximise => WindowButton::Maximise,
            Self::Close => WindowButton::Close,
        }
    }
}

/// The window buttons a desktop shows, in its order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Buttons {
    pub order: Vec<Button>,
    /// Whether they sit at the start of the bar, where macOS and some Linux desktops keep them.
    pub at_start: bool,
}

impl Buttons {
    /// Reads a `button-layout` value such as `appmenu:minimize,maximize,close`: what comes before the colon
    /// sits at the start of the title bar and what comes after at the end. Names that are not window
    /// buttons, such as `appmenu`, are passed over.
    ///
    /// A layout with buttons on both sides keeps the side that holds Close, since the bar has one group.
    pub fn parse(layout: &str) -> Self {
        let side = |names: &str| -> Vec<Button> {
            let button = |name: &str| match name.trim() {
                "minimize" => Some(Button::Minimise),
                "maximize" => Some(Button::Maximise),
                "close" => Some(Button::Close),
                _ => None,
            };
            names.split(',').filter_map(button).collect()
        };
        let (start, end) = layout.split_once(':').unwrap_or(("", layout));
        let (start, end) = (side(start), side(end));
        let at_start = match (start.contains(&Button::Close), end.contains(&Button::Close)) {
            (true, false) => true,
            (false, true) => false,
            _ => end.is_empty() && !start.is_empty(),
        };
        Self { order: if at_start { start } else { end }, at_start }
    }

    /// What a desktop shows when it cannot be asked: Close alone on GNOME, all three elsewhere.
    ///
    /// `desktop` is `XDG_CURRENT_DESKTOP`, a colon-separated list such as `ubuntu:GNOME`.
    pub fn default_for(desktop: &str) -> Self {
        let names: Vec<String> = desktop.split(':').map(str::to_ascii_lowercase).collect();
        let is = |name: &str| names.iter().any(|desktop| desktop == name);
        let order = if is("gnome") && !is("ubuntu") {
            vec![Button::Close]
        } else {
            vec![Button::Minimise, Button::Maximise, Button::Close]
        };
        Self { order, at_start: false }
    }

    /// The buttons to draw before the desktop has answered.
    pub fn guess() -> Self {
        Self::default_for(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default())
    }

    /// Asks the desktop for its layout through the settings portal. `None` when there is no portal, or it
    /// does not know the setting. This waits for the answer, so call it off the main thread.
    pub fn ask() -> Option<Self> {
        portal::button_layout().map(|layout| Self::parse(&layout))
    }
}

/// Whether the desktop asks for less motion. `None` when there is no portal, or it does not say. This
/// waits for the answer, so call it off the main thread.
pub fn reduced_motion() -> Option<bool> {
    // The setting every desktop is meant to share, then the one GNOME has always had.
    let asked = portal::number("org.freedesktop.appearance", "reduced-motion").map(|reduced| reduced == 1);
    let asked =
        asked.or_else(|| portal::flag("org.gnome.desktop.interface", "enable-animations").map(|animated| !animated));
    // Windows has one switch, "Animation effects".
    asked.or_else(|| letters_frame::animations().map(|animated| !animated))
}

/// Whether the desktop asks its apps to be dark. `None` when there is no portal, or the desktop has no
/// preference. This waits for the answer, so call it off the main thread.
///
/// Only a Linux desktop is asked here: winit hears it from macOS and Windows, and says nothing on Linux.
pub fn dark() -> Option<bool> {
    scheme(portal::number("org.freedesktop.appearance", "color-scheme")?)
}

/// Calls `changed` each time the desktop changes what [`dark`] answers, for as long as there is a portal
/// to hear from. This does not come back while there is one, so call it on a thread of its own.
pub fn watch_dark(mut changed: impl FnMut(Option<bool>)) {
    portal::watch("org.freedesktop.appearance", "color-scheme", |value| changed(scheme(value)));
}

/// What a `color-scheme` of the portal asks for: 1 prefers dark, 2 prefers light, and anything else
/// leaves it to the app.
fn scheme(value: u32) -> Option<bool> {
    match value {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod portal {
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::{OwnedValue, Value};

    /// Calls `changed` with each new number the portal announces for one setting, until the bus is gone.
    pub fn watch(namespace: &str, key: &str, mut changed: impl FnMut(u32)) {
        let Some(settings) = Connection::session().ok().and_then(|connection| settings(&connection)) else { return };
        let Ok(signals) = settings.receive_signal("SettingChanged") else { return };
        for signal in signals {
            let Ok((in_namespace, of_key, value)) = signal.body().deserialize::<(String, String, OwnedValue)>() else {
                continue;
            };
            if let (true, Value::U32(number)) = (in_namespace == namespace && of_key == key, plain(&value)) {
                changed(*number);
            }
        }
    }

    fn settings(connection: &Connection) -> Option<Proxy<'static>> {
        Proxy::new(
            connection,
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings",
        )
        .ok()
    }

    pub fn button_layout() -> Option<String> {
        let value = read("org.gnome.desktop.wm.preferences", "button-layout")?;
        match plain(&value) {
            Value::Str(text) => Some(text.to_string()),
            _ => None,
        }
    }

    pub fn flag(namespace: &str, key: &str) -> Option<bool> {
        let value = read(namespace, key)?;
        match plain(&value) {
            Value::Bool(flag) => Some(*flag),
            _ => None,
        }
    }

    pub fn number(namespace: &str, key: &str) -> Option<u32> {
        let value = read(namespace, key)?;
        match plain(&value) {
            Value::U32(number) => Some(*number),
            _ => None,
        }
    }

    fn read(namespace: &str, key: &str) -> Option<OwnedValue> {
        let settings = settings(&Connection::session().ok()?)?;
        // `ReadOne` is the current call. Older portals only have `Read`, which wraps its answer once more.
        settings.call("ReadOne", &(namespace, key)).or_else(|_| settings.call("Read", &(namespace, key))).ok()
    }

    /// The value inside, however many variants deep the portal wrapped it.
    fn plain<'a>(value: &'a Value<'a>) -> &'a Value<'a> {
        match value {
            Value::Value(inner) => plain(inner),
            plain => plain,
        }
    }
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
mod portal {
    pub fn button_layout() -> Option<String> {
        None
    }

    pub fn flag(_namespace: &str, _key: &str) -> Option<bool> {
        None
    }

    pub fn number(_namespace: &str, _key: &str) -> Option<u32> {
        None
    }

    pub fn watch(_namespace: &str, _key: &str, _changed: impl FnMut(u32)) {}
}
