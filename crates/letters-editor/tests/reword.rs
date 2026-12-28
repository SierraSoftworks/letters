//! Passages made to read as other words, and edits that another hand makes in the writer's session.

mod common;

use common::Harness;
use letters_editor::{Command, Hand, Rewording};
use letters_model::{BlockId, ReplicaId};

/// The passages a list of `(block, words, words to read as)` names, by where the words are.
fn passages(editor: &Harness, asked: &[(usize, &str, &str)]) -> Vec<Rewording> {
    let doc = editor.editor.doc();
    let passage = |(block, words, with): &(usize, &str, &str)| {
        let block = &doc.blocks[*block];
        let start = block.plain_text().find(words).expect("the words are in the block");
        Rewording { block: block.id.clone(), range: start..start + words.len(), with: (*with).to_owned() }
    };
    asked.iter().map(passage).collect()
}

#[test]
fn a_passage_reads_as_other_words_and_keeps_the_formatting_of_what_stays() {
    // The document, the passages with what they are to read as, and what the document reads then.
    let cases = [
        (
            "p The **slates** are loose.|",
            vec![(0, "slates are loose", "slates have slipped")],
            "p The **slates** have slipped.|",
        ),
        ("p The **old slates** go.|", vec![(0, "old slates", "worn tiles")], "p The **worn tiles** go.|"),
        (
            "p See [the plan](https://a.example) now|",
            vec![(0, "now", "right now")],
            "p See [the plan](https://a.example) right now|",
        ),
        ("p One **two** three|", vec![(0, "two three", "two and three")], "p One **two** and three|"),
        ("p One two|\np Three four", vec![(1, "Three", "3"), (0, "One", "1")], "p 1 two|\np 3 four"),
        ("p One two three|", vec![(0, " two", "")], "p One three|"),
    ];
    for (doc, asked, reads) in cases {
        let mut editor = Harness::new(doc);
        let command = Command::Reword(passages(&editor, &asked));
        assert!(editor.editor.applies(&command), "{doc}");
        editor.run(command);
        assert_eq!(editor.state(), reads, "{doc}");
        editor.key("Mod+z");
        assert_eq!(editor.state(), doc, "one step back");
    }
}

#[test]
fn a_passage_that_is_gone_or_reads_so_already_is_left_alone() {
    let mut editor = Harness::new("p One two|");
    let same = passages(&editor, &[(0, "two", "two")]);
    let gone = Rewording { block: BlockId::new("gone"), range: 0..3, with: "x".into() };
    let long = Rewording { range: 4..70, with: "x".into(), ..same[0].clone() };
    for asked in [same.clone(), vec![gone], vec![long]] {
        assert!(!editor.editor.applies(&Command::Reword(asked.clone())), "{asked:?}");
        editor.run(Command::Reword(asked));
        assert_eq!(editor.state(), "p One two|");
    }
}

#[test]
fn what_another_hand_writes_carries_its_name_and_the_writer_undoes_it() {
    let mut editor = Harness::new("p Slates|");
    editor.editor.set_author("Ana");
    editor.type_text(" slip");
    let hand = Hand { replica: ReplicaId::new("another"), name: "Claude for Ana".into() };
    let command = Command::Reword(passages(&editor, &[(0, "slip", "fall")]));
    editor.editor.run_as(&hand, command, &mut editor.platform);
    editor.type_text(" off");
    assert_eq!(editor.state(), "p Slates fall off|");
    let names = |editor: &mut Harness| -> Vec<String> {
        let steps = editor.editor.timeline();
        steps.iter().flat_map(|step| &step.authors).map(|(name, _)| name.clone()).collect()
    };
    assert_eq!(names(&mut editor), ["Ana", "Claude for Ana", "Ana"]);
    editor.key("Mod+z");
    editor.key("Mod+z");
    assert_eq!(editor.state(), "p Slates slip|");
}
