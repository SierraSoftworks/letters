//! Text macOS inserts with no key press is heard, and text winit reports itself is not heard twice.
//!
//! A class stands in for winit's view: it has the methods AppKit calls, and its `keyDown:` hands the
//! key's text to `insertText:replacementRange:` as AppKit's own does.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    mac::run();
    println!("inserted: ok");
}

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::{Cell, RefCell};
    use std::ptr::NonNull;
    use std::rc::Rc;

    use objc2::declare::ClassBuilder;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, Bool, NSObject, Sel};
    use objc2::{ClassType, msg_send, msg_send_id, sel};
    use objc2_foundation::{NSRange, NSString};
    use raw_window_handle::{AppKitWindowHandle, HandleError, HasWindowHandle, RawWindowHandle, WindowHandle};

    thread_local! {
        /// Whether the stand-in says a composition is under way.
        static COMPOSING: Cell<bool> = const { Cell::new(false) };
        /// How often the stand-in's own text method ran, which the wrapper must still call.
        static OWN: Cell<usize> = const { Cell::new(0) };
    }

    const NOWHERE: NSRange = NSRange { location: usize::MAX, length: 0 };

    extern "C" fn has_marked_text(_this: &AnyObject, _sel: Sel) -> Bool {
        Bool::new(COMPOSING.get())
    }

    extern "C" fn insert_text(_this: &AnyObject, _sel: Sel, _text: *mut AnyObject, _range: NSRange) {
        OWN.set(OWN.get() + 1);
    }

    extern "C" fn key_down(this: &AnyObject, _sel: Sel, event: *mut AnyObject) {
        // The "event" of this stand-in is the text its key types.
        // SAFETY: the class has this method, which takes an object and a range and returns nothing.
        let _: () = unsafe { msg_send![this, insertText: event, replacementRange: NOWHERE] };
    }

    struct View(Retained<AnyObject>);

    impl HasWindowHandle for View {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            let view = NonNull::from(&*self.0).cast();
            // SAFETY: the object lives as long as `self`, which the handle borrows.
            Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::AppKit(AppKitWindowHandle::new(view))) })
        }
    }

    fn view() -> View {
        let mut class = ClassBuilder::new("LettersTestView", NSObject::class()).expect("the class is new");
        // SAFETY: each function takes what its selector's method is called with.
        unsafe {
            class.add_method(sel!(hasMarkedText), has_marked_text as extern "C" fn(_, _) -> _);
            class.add_method(sel!(insertText:replacementRange:), insert_text as extern "C" fn(_, _, _, _));
            class.add_method(sel!(keyDown:), key_down as extern "C" fn(_, _, _));
        }
        // SAFETY: a class of `NSObject` with no state of its own is made as `NSObject` is.
        View(unsafe { msg_send_id![class.register(), new] })
    }

    pub fn run() {
        let view = view();
        let heard = Rc::new(RefCell::new(Vec::new()));
        let hears = heard.clone();
        assert!(letters_frame::hear_inserted_text(&view, move |text| hears.borrow_mut().push(text)));

        let insert = |text: &str| {
            let text = NSString::from_str(text);
            // SAFETY: the class has this method, which takes an object and a range and returns nothing.
            let _: () = unsafe { msg_send![&*view.0, insertText: &*text, replacementRange: NOWHERE] };
        };
        let press = |text: &str| {
            let text = NSString::from_str(text);
            // SAFETY: the class has this method, which takes an object and returns nothing.
            let _: () = unsafe { msg_send![&*view.0, keyDown: &*text] };
        };

        // A character picked in the viewer: no key, no composition.
        insert("😀");
        assert_eq!(*heard.borrow(), ["😀"], "text with no key press is heard");
        // What a key types is in the key's own event.
        press("a");
        // What ends a composition is winit's to report.
        COMPOSING.set(true);
        insert("日本");
        COMPOSING.set(false);
        // A control character is a command, not text.
        insert("\r");
        assert_eq!(*heard.borrow(), ["😀"], "nothing else is heard");
        // And text is heard again once the key and the composition are over.
        insert("👍🏽");
        assert_eq!(heard.borrow().len(), 2);
        assert_eq!(OWN.get(), 5, "the view's own method still runs each time");
    }
}
