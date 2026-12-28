//! What an assistant wrote is exported as the blocks it holds, without the prompt.

use letters_convert::{Target, losses, to_docx, to_html, to_html_fragment, to_markdown};
use letters_model::{Block, BlockKind, Body, Document, Generated, ListKind, Notes, Style};

/// A list whose middle item an assistant wrote.
fn list() -> Document {
    let item = |id: &str, text: &str| Block::text(id, BlockKind::ListItem { list: ListKind::Ordered, depth: 0 }, text);
    let made = Generated { prompt: "The secret prompt".into(), assistant: "Claude".into(), ..Generated::default() };
    let made =
        Block { body: Body::Blocks(vec![item("b", "Dory")]), ..Block::new("g", BlockKind::Generated(Box::new(made))) };
    Document { blocks: vec![item("a", "Skiff"), made, item("c", "Punt")], ..Document::default() }
}

#[test]
fn an_export_is_that_of_the_blocks_alone() {
    let (doc, style, notes) = (list(), Style::default(), Notes::default());
    let plain = doc.plain().into_owned();
    let html = |doc: &Document| to_html(doc, &style, "Boats", &mut |_| None);
    let docx = |doc: &Document| to_docx(doc, &style, &notes, "Boats", &mut |_| None);
    assert_eq!(to_markdown(&doc), "1. Skiff\n2. Dory\n3. Punt\n");
    assert_eq!(html(&doc), html(&plain));
    assert_eq!(to_html_fragment(&doc.blocks), to_html_fragment(&plain.blocks));
    assert_eq!(docx(&doc), docx(&plain));
    for text in [html(&doc), to_html_fragment(&doc.blocks), to_markdown(&doc)] {
        assert!(!text.contains("secret"), "{text}");
    }
    for target in [Target::Markdown, Target::Html, Target::Docx, Target::Pdf] {
        assert_eq!(losses(&doc, &notes, target), losses(&plain, &notes, target), "{target:?}");
    }
}
