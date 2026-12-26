//! The Password dialog: setting a document's password, taking it off, typing it to open a document, and
//! that what is typed stays in its field.

use letters_test::{Found, Harness, Role};
use letters_ui::{Password, Request, Unlock};

const TEXT: &str = "# Roof plan\n\nThe roofer needs the scaffold up by 3 March.";
const PHRASE: &str = "scaffold lantern goose";
const MARK: &str = "Protected with a password";
const WRONG: &str = "That password did not open this document.";

/// A window whose shell keeps passwords, on a document with or without one.
fn kept(protected: bool) -> Harness {
    let mut window = Harness::doc(TEXT);
    window.ui().set_protected(Some(protected));
    window
}

fn open(window: &mut Harness) {
    window.click(Role::Button, "More").click(Role::MenuItem, "Password").assert_open(Role::Dialog, "Password");
}

fn field(window: &mut Harness, name: &str) -> Found {
    window.find(Role::PasswordInput, name).unwrap_or_else(|| panic!("the field {name:?}"))
}

/// Types into the field with this name.
fn fill(window: &mut Harness, name: &str, typed: &str) {
    let at = field(window, name).center();
    window.click_at(at).type_text(typed);
}

fn password(typed: &str) -> Option<Password> {
    Some(Password::new(typed))
}

fn said(window: &mut Harness, role: Role, text: &str) -> bool {
    window.find(role, text).is_some()
}

#[test]
fn a_password_is_set_once_it_is_typed_twice_alike() {
    // What is typed first and again, and whether the shell is asked.
    let cases = [(PHRASE, PHRASE, true), (PHRASE, "scaffold lantern", false), (PHRASE, "", false), ("", "", false)];
    for (first, again, asked) in cases {
        let mut window = kept(false);
        open(&mut window);
        let focused = window.focused().expect("the dialog takes the keyboard");
        assert_eq!((focused.role, focused.name.as_str()), (Role::PasswordInput, "New password"));
        window.type_text(first);
        fill(&mut window, "Repeat password", again);
        let set = window.find(Role::Button, "Set a password").expect("the button");
        assert_eq!(set.disabled, !asked, "{first:?} then {again:?}");
        window.key("Enter");
        let expected: Vec<Request> =
            asked.then(|| Request::SetPassword { current: None, password: password(first) }).into_iter().collect();
        assert_eq!(window.ui().take_requests(), expected, "{first:?} then {again:?}");
        assert_eq!(said(&mut window, Role::Status, "Encrypting the document."), asked, "the wait is said at once");
    }
}

#[test]
fn the_dialog_goes_and_the_bar_marks_the_document_once_the_shell_has_protected_it() {
    let mut window = kept(false);
    assert!(window.find(Role::Button, MARK).is_none());
    open(&mut window);
    window.type_text(PHRASE);
    fill(&mut window, "Repeat password", PHRASE);
    window.click(Role::Button, "Set a password");
    window.ui().take_requests();

    // The shell is asked once, however long it takes.
    window.key("Enter");
    assert_eq!(window.ui().take_requests(), []);
    window.ui().set_protected(Some(true));
    window.assert_closed(Role::Dialog, "Password");

    // The mark leads back to the dialog, which has forgotten what was typed.
    window.click(Role::Button, MARK).assert_open(Role::Dialog, "Password");
    assert_eq!(field(&mut window, "New password").value.as_deref(), Some(""));
    window.assert_markdown(TEXT);
}

#[test]
fn a_password_comes_off_with_the_password_typed_again() {
    let mut window = kept(true);
    open(&mut window);
    let remove = |window: &mut Harness| window.find(Role::Button, "Remove password").expect("the button");
    assert!(remove(&mut window).disabled, "nothing is typed yet");
    fill(&mut window, "Current password", "not it");
    window.click(Role::Button, "Remove password");
    let asked = Request::SetPassword { current: password("not it"), password: None };
    assert_eq!(window.ui().take_requests(), [asked]);

    // A refusal is said in the dialog, and goes with the next thing typed.
    let why = "That is not this document\u{2019}s password.";
    window.ui().refuse_password(why);
    assert!(said(&mut window, Role::Alert, why));
    fill(&mut window, "Current password", "x");
    assert!(!said(&mut window, Role::Alert, why));
    window.click(Role::Button, "Remove password");
    window.ui().take_requests();
    window.ui().set_protected(Some(false));
    window.assert_closed(Role::Dialog, "Password");
    assert!(window.find(Role::Button, MARK).is_none());
}

#[test]
fn a_document_that_waits_for_its_password_is_opened_or_let_be() {
    let waits = |wrong: bool| Some(Unlock { name: "Roof plan.let".into(), wrong });
    let mut window = Harness::doc(TEXT);
    window.ui().ask_password(waits(false));
    window.assert_open(Role::Dialog, "Password");
    assert!(window.find(Role::Button, "Open").expect("the button").disabled, "nothing is typed yet");
    window.type_text("not it").key("Enter");
    assert_eq!(window.ui().take_requests(), [Request::Unlock(Password::new("not it"))]);
    assert!(said(&mut window, Role::Status, "Opening the document."));

    // A wrong password leaves the prompt out with an empty field.
    window.ui().ask_password(waits(true));
    assert!(said(&mut window, Role::Alert, WRONG));
    assert_eq!(field(&mut window, "Current password").value.as_deref(), Some(""));
    window.type_text(PHRASE).click(Role::Button, "Open");
    assert_eq!(window.ui().take_requests(), [Request::Unlock(Password::new(PHRASE))]);
    window.ui().ask_password(None);
    window.assert_closed(Role::Dialog, "Password");

    // Every way out of the prompt lets the document be, and the page under it was never typed on.
    for leave in ["Cancel", "Close"] {
        window.ui().ask_password(waits(false));
        window.click(Role::Button, leave).assert_closed(Role::Dialog, "Password");
        assert_eq!(window.ui().take_requests(), [Request::CancelUnlock], "{leave}");
    }
    window.ui().ask_password(waits(false));
    window.key("Escape").assert_closed(Role::Dialog, "Password");
    assert_eq!(window.ui().take_requests(), [Request::CancelUnlock]);
    window.assert_markdown(TEXT);
}

#[test]
fn what_is_typed_into_a_password_field_stays_in_it() {
    let mut window = kept(false);
    open(&mut window);
    window.type_text("n\u{e9}e 42");
    let shown = field(&mut window, "New password").value.expect("a value");
    assert_eq!(shown.chars().count(), 6, "a dot for each character");
    assert!(!shown.contains(['n', '4', '2']), "{shown:?}");

    // Neither a copy nor a cut carries it out, and the field still edits.
    window.key("Mod+a").key("Mod+c").key("Mod+x");
    assert_eq!(window.platform.clipboard, None);
    assert_eq!(field(&mut window, "New password").value.map(|shown| shown.chars().count()), Some(6));
    window.key("Backspace");
    assert_eq!(field(&mut window, "New password").value.as_deref(), Some(""));
    let printed = format!("{:?}", Request::Unlock(Password::new(PHRASE)));
    assert!(!printed.contains("scaffold"), "{printed}");
}

#[test]
fn the_dialog_is_offered_where_a_password_can_be_set() {
    // A shell that keeps no passwords, and a document that can have none.
    for told in [None, Some(None)] {
        let mut window = Harness::doc(TEXT);
        if let Some(protected) = told {
            window.ui().set_protected(protected);
        }
        window.click(Role::Button, "More");
        assert!(window.find(Role::MenuItem, "Password").is_none(), "{told:?}");
    }
}

#[test]
fn a_meter_under_the_fields_says_how_well_the_new_password_holds() {
    let cases = [("roof", "Weak"), ("roofplan2026", "Fair"), (PHRASE, "Strong")];
    for (typed, strength) in cases {
        let mut window = kept(false);
        open(&mut window);
        let empty = window.find(Role::Meter, "Password strength").expect("the meter, before anything is typed");
        fill(&mut window, "New password", typed);
        let meter = window.find(Role::Meter, &format!("Password strength: {strength}"));
        let meter = meter.unwrap_or_else(|| panic!("{typed:?} reads as {strength}"));
        let below = field(&mut window, "Repeat password").bounds;
        assert!(meter.bounds.y >= below.y + below.height, "{typed:?}: under both fields");
        assert_eq!(meter.bounds.y, empty.bounds.y, "{typed:?}: the dialog does not move as it fills");

        // It stays while the two passwords differ, which is said beside it.
        fill(&mut window, "Repeat password", "something else");
        assert!(said(&mut window, Role::Alert, "The two passwords are not the same."));
        assert!(window.find(Role::Meter, &format!("Password strength: {strength}")).is_some(), "{typed:?}");
    }
}
