//! What an assistant wrote: it is edited as if nothing were around it, and keeps its mark until that is
//! taken off.

mod common;

use common::{Do, Do::K, Do::T, Harness, canon};
use letters_editor::Command;
use letters_model::{BlockId, BlockKind, Document, Tone};

const TWO: &str = "p zero\nai> p one\nai> p two\np three";

/// Runs each script on its document and compares what it leaves.
fn play(cases: &[(&str, &[Do], &str)]) {
    for (before, script, after) in cases {
        let mut editor = Harness::new(before);
        editor.play(script);
        assert_eq!(editor.state(), canon(after), "{script:?} on {before:?}");
    }
}

fn made(doc: &Document) -> Vec<BlockId> {
    doc.walk().filter(|block| matches!(block.kind, BlockKind::Generated(_))).map(|block| block.id.clone()).collect()
}

#[test]
fn it_is_typed_in_and_deleted_as_any_text() {
    play(&[
        ("p zero\nai> p one|\nai> p two", &[T("!")], "p zero\nai> p one!|\nai> p two"),
        ("p zero\nai> p one|\nai> p two", &[K("Enter"), T("x")], "p zero\nai> p one\nai> p x|\nai> p two"),
        // Nothing shows where it starts, so Backspace there joins the lines as anywhere else.
        ("p zero\nai> p |one\nai> p two", &[K("Backspace")], "p zero|one\nai> p two"),
        ("ai> p one\np |two", &[K("Backspace")], "ai> p one|two"),
        ("p zero\nai> p |one", &[K("Backspace")], "p zero|one"),
        ("p ze^ro\nai> p one\nai> p t|wo", &[K("Backspace")], "p ze|wo"),
    ]);
}

#[test]
fn a_line_started_at_its_edge_is_the_authors_own() {
    play(&[
        ("ai> p one\nai> p two|\np three", &[K("Enter"), T("x")], "ai> p one\nai> p two\np x|\np three"),
        ("p zero\nai> p |one\nai> p two", &[K("Enter")], "p zero\np\nai> p |one\nai> p two"),
        // A list goes on until Enter on an empty item ends it.
        ("ai> ul one|", &[K("Enter"), T("x")], "ai> ul one\nai> ul x|"),
        ("ai> ul one|", &[K("Enter"), K("Enter"), K("Enter"), T("x")], "ai> ul one\np\np x|"),
    ]);
}

#[test]
fn a_quote_goes_inside_it_or_round_all_of_it() {
    // The selection, what is asked, and how many blocks an assistant wrote hold a quote or stand in one.
    let quote = || Command::SetBlock(BlockKind::Quote);
    let mut inside = Harness::new("p zero\nai> p one|\nai> p two");
    inside.run(quote());
    let doc = inside.editor.doc();
    let block = doc.block(&made(doc)[0]).expect("it stays");
    assert_eq!(doc.blocks.len(), 2);
    assert_eq!(block.body.blocks()[0].kind, BlockKind::Quote);

    let mut across = Harness::new("p ze^ro\nai> p one|\nai> p two");
    across.run(Command::SetBlock(BlockKind::callout(Tone::Tip)));
    let doc = across.editor.doc();
    assert_eq!(doc.blocks.len(), 1);
    let kinds: Vec<bool> =
        doc.blocks[0].body.blocks().iter().map(|b| matches!(b.kind, BlockKind::Generated(_))).collect();
    assert_eq!(kinds, [false, true], "it goes in whole");
}

#[test]
fn its_mark_comes_off_in_one_step_that_can_be_undone() {
    let mut editor = Harness::new("p zero|\nai> p one\nai> p two\np three");
    let before = editor.editor.doc().clone();
    let block = made(&before)[0].clone();
    assert!(editor.editor.applies(&Command::Unmark(block.clone())));
    editor.run(Command::Unmark(block.clone()));
    assert_eq!(editor.state(), canon("p zero|\np one\np two\np three"));
    assert!(!editor.editor.applies(&Command::Unmark(block)));
    editor.run(Command::Undo);
    assert_eq!(editor.editor.doc().blocks, before.blocks, "the prompt is back");
}

#[test]
fn a_copy_brings_the_mark_only_when_it_is_of_the_whole() {
    // What is copied, and whether what is pasted elsewhere says that an assistant wrote it.
    let cases = [
        ("p zero\nai> p ^one\nai> p two|\np three", 1),
        ("p ^zero\nai> p one\nai> p two\np three|", 1),
        ("p zero\nai> p o^ne\nai> p two|\np three", 0),
        ("p zero\nai> p ^one|\nai> p two\np three", 0),
    ];
    for (state, marked) in cases {
        let mut source = Harness::new(state);
        source.run(Command::Copy);
        let mut target = Harness::new("p |");
        target.platform.clip = source.platform.clip.clone();
        target.run(Command::Paste);
        assert_eq!(made(target.editor.doc()).len(), marked, "from {state:?}: {}", target.state());
        // Pasted into something an assistant wrote, it is under that one's mark.
        let mut within = Harness::new("ai> p x|\nai> p y");
        within.platform.clip = source.platform.clip.clone();
        within.run(Command::Paste);
        assert_eq!(made(within.editor.doc()).len(), 1, "from {state:?}: {}", within.state());
    }
}

#[test]
fn everything_it_holds_can_go() {
    let mut editor = Harness::new(TWO);
    let block = made(editor.editor.doc())[0].clone();
    editor.run(Command::Unmark(block));
    editor.run(Command::Undo);
    editor.run(Command::SelectAll);
    editor.key("Backspace");
    assert_eq!(made(editor.editor.doc()).len(), 0);
}
