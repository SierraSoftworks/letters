//! A zoomed layout: the same lines, every length times the zoom.

use letters_layout::DocLayout;
use letters_model::{Align, Pos, Selection, Style};
use letters_render::{Item, Point, Rect};

mod common;
use common::*;

/// A document of prose, a picture and a table, laid out to show `zoom` times its size in a column that is
/// `zoom` times [`WIDTH`].
fn zoomed(zoom: f32) -> DocLayout {
    let rows: [&[&str]; 2] = [&["Household", "Rate"], &[PROSE, "9%"]];
    let blocks = vec![
        paragraph("a", PROSE),
        figure("f", (300.0, 200.0), "A slate"),
        table("t", &[Align::Start, Align::End], true, &rows),
        paragraph("z", PROSE),
    ];
    let mut layout = DocLayout::new(fonts());
    layout.set_zoom(zoom);
    layout.update(&doc(blocks), &Style::default(), WIDTH * zoom, None);
    settled(&mut layout);
    layout
}

fn times(rect: Rect, zoom: f32) -> Rect {
    Rect::new(rect.x * zoom, rect.y * zoom, rect.width * zoom, rect.height * zoom)
}

fn close(a: Rect, b: Rect) -> bool {
    [(a.x, b.x), (a.y, b.y), (a.width, b.width), (a.height, b.height)].iter().all(|(a, b)| (a - b).abs() < 0.01)
}

#[test]
fn a_zoomed_page_is_the_same_page_larger() {
    let plain = zoomed(1.0);
    for zoom in [0.5, 1.25, 2.5] {
        let layout = zoomed(zoom);
        assert!((layout.height() - plain.height() * zoom).abs() < 0.01, "height at {zoom}");

        // Lines break where they did: the caret at every tenth byte of the last paragraph stands where it
        // stood, times the zoom, and a point there finds the same place again.
        for offset in (0..PROSE.len()).step_by(10) {
            let pos = Pos::new("z", offset);
            let (was, is) = (plain.caret(&pos).unwrap(), layout.caret(&pos).unwrap());
            assert!(close(is, times(was, zoom)), "caret at {offset} zoomed {zoom}: {is:?} for {was:?}");
            let middle = Point { x: is.x, y: is.y + is.height / 2.0 };
            assert_eq!(layout.hit(middle), plain.hit(Point { x: was.x, y: was.y + was.height / 2.0 }));
        }

        let all = Selection { anchor: Pos::new("a", 0), head: Pos::new("z", PROSE.len()) };
        let (was, is) = (plain.selection(&all), layout.selection(&all));
        assert_eq!(was.len(), is.len(), "selected lines at {zoom}");
        assert!(was.iter().zip(&is).all(|(was, is)| close(*is, times(*was, zoom))));

        let (was, is) = (plain.figure(&"f".into()).unwrap(), layout.figure(&"f".into()).unwrap());
        assert!(close(is.image, times(was.image, zoom)), "picture at {zoom}");
        let (was, is) = (&plain.tables(everything())[0], &layout.tables(everything())[0]);
        assert!(close(is.rect, times(was.rect, zoom)), "table at {zoom}");
    }
}

#[test]
fn a_zoomed_page_paints_what_its_viewport_shows_at_its_size() {
    let (plain, layout) = (zoomed(1.0), zoomed(2.0));
    let (was, is) = (painted(&plain, everything()), painted(&layout, everything()));
    assert_eq!(was.len(), is.len());
    let sizes = |items: &[Item]| -> Vec<f32> {
        let sizes = items.iter().filter_map(|item| match item {
            Item::Glyphs { size, .. } => Some(*size),
            _ => None,
        });
        sizes.collect()
    };
    assert!(sizes(&was).iter().zip(sizes(&is)).all(|(was, is)| (is - was * 2.0).abs() < 0.01));
    assert!(!sizes(&is).is_empty());

    // The viewport is counted as the page shows: the top half of the zoomed page holds what the top half
    // of the plain one does.
    let half = |layout: &DocLayout| Rect::new(0.0, 0.0, f32::MAX, layout.height() / 2.0);
    assert_eq!(painted(&plain, half(&plain)).len(), painted(&layout, half(&layout)).len());
}
