//! Text macOS inserts with no key press: a character picked in the Character Viewer, and what any other
//! text service or picker hands to the focused view.
//!
//! AppKit gives such text to the view's `insertText:replacementRange:`. winit 0.30 takes text there only
//! to end a composition, since what a key types reaches it in the key's own event, so text that comes
//! with neither was dropped. The view's two methods are wrapped here: the text one, to hear of it, and the
//! key one, to know which text a key event already carries.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::OnceLock;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, Imp, Sel};
use objc2::{class, msg_send, msg_send_id, sel};
use objc2_foundation::{MainThreadMarker, NSRange, NSString};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

type KeyDown = unsafe extern "C" fn(*mut AnyObject, Sel, *mut AnyObject);
type InsertText = unsafe extern "C" fn(*mut AnyObject, Sel, *mut AnyObject, NSRange);

/// winit's own two methods, kept when they were wrapped. They are what the wrappers call first.
static WRAPPED: OnceLock<(KeyDown, InsertText)> = OnceLock::new();

/// Who hears of a view's text.
type Hears = Rc<dyn Fn(String)>;

thread_local! {
    /// Whether a key press is being worked through, whose text winit reports itself.
    static IN_KEY: Cell<bool> = const { Cell::new(false) };
    /// Who hears of each view's text, by the view's address.
    static HEARD: RefCell<Vec<(usize, Hears)>> = const { RefCell::new(Vec::new()) };
}

/// Has `heard` called with text the system inserts in a window with no key press and no composition,
/// which winit does not report. `false` off the main thread, when the window is not AppKit's, or when
/// its view has not the two methods: nothing has changed then.
pub fn hear_inserted_text(window: &impl HasWindowHandle, heard: impl Fn(String) + 'static) -> bool {
    if MainThreadMarker::new().is_none() {
        return false;
    }
    let Some(RawWindowHandle::AppKit(handle)) = window.window_handle().ok().map(|handle| handle.as_raw()) else {
        return false;
    };
    let view: *mut AnyObject = handle.ns_view.as_ptr().cast();
    // SAFETY: the handle holds the window's content view, an object that lives while `window` is borrowed.
    let class = unsafe { &*view }.class();
    let (Some(key), Some(text)) =
        (class.instance_method(sel!(keyDown:)), class.instance_method(sel!(insertText:replacementRange:)))
    else {
        return false;
    };
    WRAPPED.get_or_init(|| {
        let wrap_key: KeyDown = key_down;
        let wrap_text: InsertText = insert_text;
        // SAFETY: both methods are AppKit's, whose arguments are fixed: an object for `keyDown:`, an
        // object and an `NSRange` for `insertText:replacementRange:`, and neither returns anything. The
        // wrappers take the same, so each pointer is changed to and from `Imp` as the function it is. They
        // are set on the main thread, where views are called, and each calls the method it took the
        // place of.
        unsafe {
            let was_key = key.set_implementation(std::mem::transmute::<KeyDown, Imp>(wrap_key));
            let was_text = text.set_implementation(std::mem::transmute::<InsertText, Imp>(wrap_text));
            (std::mem::transmute::<Imp, KeyDown>(was_key), std::mem::transmute::<Imp, InsertText>(was_text))
        }
    });
    let heard: Hears = Rc::new(heard);
    HEARD.with_borrow_mut(|all| {
        all.retain(|(of, _)| *of != view as usize);
        all.push((view as usize, heard));
    });
    true
}

unsafe extern "C" fn key_down(this: *mut AnyObject, sel: Sel, event: *mut AnyObject) {
    let Some((original, _)) = WRAPPED.get() else { return };
    let was = IN_KEY.replace(true);
    // SAFETY: winit's own method, called with what AppKit called this one with.
    unsafe { original(this, sel, event) };
    IN_KEY.set(was);
}

unsafe extern "C" fn insert_text(this: *mut AnyObject, sel: Sel, string: *mut AnyObject, range: NSRange) {
    let Some((_, original)) = WRAPPED.get() else { return };
    // Text that ends a composition is winit's to report, and it clears the marked text as it does.
    // SAFETY: `this` is the view AppKit called, which answers `hasMarkedText` as every text input client
    // does, with a `BOOL`.
    let composing: Bool = unsafe { msg_send![this, hasMarkedText] };
    // SAFETY: winit's own method, called with what AppKit called this one with.
    unsafe { original(this, sel, string, range) };
    if IN_KEY.get() || composing.as_bool() || string.is_null() {
        return;
    }
    // SAFETY: AppKit hands this method an `NSString` or an `NSAttributedString`, alive for the call, and
    // the second gives its text as an `NSString` it owns. Both answer `isKindOfClass:` with a `BOOL`.
    let text = unsafe {
        let attributed: Bool = msg_send![string, isKindOfClass: class!(NSAttributedString)];
        let plain: Option<Retained<NSString>> =
            if attributed.as_bool() { msg_send_id![string, string] } else { Retained::retain(string.cast()) };
        plain.map(|plain| plain.to_string())
    };
    let Some(text) = text.filter(|text| !text.is_empty() && !text.chars().any(char::is_control)) else { return };
    let view = this as *const c_void as usize;
    // Cloned out first: what hears may open or close a window, which changes the list.
    let heard = HEARD.with_borrow(|all| all.iter().find(|(of, _)| *of == view).map(|(_, heard)| heard.clone()));
    if let Some(heard) = heard {
        heard(text);
    }
}
