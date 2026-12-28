//! What an assistant wrote: a block that keeps its prompt around ordinary blocks.

mod common;

use letters_model::{Block, BlockKind, Body, Document, Generated, Model, Op, Pos, ReplicaId, Tone};

fn holding(id: &str, kind: BlockKind, inside: Vec<Block>) -> Block {
    Block { body: Body::Blocks(inside), ..Block::new(id, kind) }
}

fn paragraph(id: &str, text: &str) -> Block {
    Block::text(id, BlockKind::Paragraph, text)
}

/// What an assistant wrote, as it stands when it has just been written.
fn made(id: &str, inside: Vec<Block>) -> Block {
    let digest = Generated::digest_of(&inside);
    let made = Generated { prompt: "Compare the boats".into(), digest, ..Generated::default() };
    holding(id, BlockKind::Generated(Box::new(made)), inside)
}

#[test]
fn a_block_knows_whether_anyone_changed_what_was_written() {
    let doc =
        Document { blocks: vec![made("g", vec![paragraph("a", "Skiff"), paragraph("b", "Dory")])], ..<_>::default() };
    // Each case: an edit, and whether the block counts as changed after it.
    let cases = [
        (vec![], false),
        (vec![Op::InsertText { at: Pos::new("a", 5), text: "s".into() }], true),
        (vec![Op::RemoveBlock { block: "b".into() }], true),
        (vec![Op::SetKind { block: "a".into(), kind: BlockKind::Heading { level: 2 } }], true),
        (vec![Op::InsertBlock { parent: None, index: 0, block: paragraph("z", "Above") }], false),
        // Text that is put back as it was reads as it was written.
        (
            vec![
                Op::InsertText { at: Pos::new("a", 5), text: "s".into() },
                Op::DeleteText { block: "a".into(), range: 5..6 },
            ],
            false,
        ),
    ];
    for (ops, expected) in cases {
        let mut model = Model::new(doc.clone(), ReplicaId::from(1));
        for op in &ops {
            model.apply([op.clone()]).expect("the edit applies");
        }
        let block = model.doc().block(&"g".into()).expect("the block stays");
        assert_eq!(block.reworked(), expected, "after {ops:?}");
    }
    assert!(!paragraph("p", "Plain").reworked());
}

#[test]
fn a_digest_goes_by_what_blocks_hold_and_not_by_their_names() {
    let digest = |id: &str, text: &str| Generated::digest_of(&[paragraph(id, text)]);
    assert_eq!(digest("a", "Skiff"), digest("b", "Skiff"));
    assert_ne!(digest("a", "Skiff"), digest("a", "Dory"));
}

#[test]
fn a_plain_document_has_the_blocks_without_the_prompt() {
    let french = Block {
        lang: Some("fr".into()),
        page_break: true,
        ..made("g", vec![paragraph("a", "Un"), paragraph("b", "Deux")])
    };
    let nested = holding("t", BlockKind::callout(Tone::Tip), vec![made("n", vec![paragraph("c", "Three")])]);
    let doc = Document { blocks: vec![french, nested, made("e", vec![])], ..Document::default() };
    let first = Block { lang: Some("fr".into()), page_break: true, ..paragraph("a", "Un") };
    let second = Block { lang: Some("fr".into()), ..paragraph("b", "Deux") };
    let callout = holding("t", BlockKind::callout(Tone::Tip), vec![paragraph("c", "Three")]);
    assert_eq!(doc.plain().blocks, [first, second, callout]);
}
