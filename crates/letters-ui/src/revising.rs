//! The document as the assistant reads it, and what it writes as the document keeps it.
//!
//! It reads and writes Markdown, which cannot say all that a document holds. So what it wrote is laid over
//! the blocks it changes: a block keeps its id, its fields and the formatting of every word that stays, and
//! only what the Markdown says otherwise is taken from it.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::mem::discriminant;

use image::ImageReader;
use letters_assist::{Passage, Piece};
use letters_convert::{MarkdownImport, from_markdown, import_markdown, to_markdown};
use letters_editor::compare;
use letters_model::{Block, BlockId, BlockKind, Body, BodyShape, Document, Mark, Run};

use crate::window::PT;

/// How far an item of a list is indented for each level it is nested. It is enough under any marker.
const INDENT: usize = 4;
/// How many words two blocks share, of all that they have, for one to be a new wording of the other.
const RELATED: f32 = 0.4;
/// The most pairs of blocks that are compared one by one. Longer changes are matched by their places.
const MOST: usize = 1 << 14;

/// The widest a picture is shown, in points, as one that is imported is.
const WIDEST: f32 = 480.0;

/// The blocks at the top of a document as the assistant reads them.
pub(crate) fn passages(doc: &Document) -> Vec<Passage> {
    let passage = |block: &Block| Passage {
        text: written(block),
        heading: match opened(block).first().map(|block| &block.kind) {
            Some(BlockKind::Heading { level }) => Some(*level),
            _ => None,
        },
        fixed: opened(block).iter().any(|block| reread(block).is_none()),
    };
    doc.blocks.iter().map(passage).collect()
}

/// What stands in place of `held` once it is to read as the Markdown `with`. A link stays one only if it
/// leads where `may` allows. `new_id` names the blocks that are new.
pub(crate) fn revised(
    held: &[Block],
    with: &str,
    may: &dyn Fn(&str) -> bool,
    new_id: &mut dyn FnMut() -> String,
) -> Vec<Block> {
    let mut out = reworded(&held.iter().flat_map(opened).cloned().collect::<Vec<_>>(), with, may, new_id);
    // What an assistant wrote before stays marked, whatever was changed in it.
    for block in held.iter().filter(|block| is_generated(block)) {
        let own = |now: &Block| block.body.blocks().iter().any(|part| part.id == now.id);
        let range = match (out.iter().position(own), out.iter().rposition(own)) {
            (Some(first), Some(last)) => first..last + 1,
            _ if held.len() == 1 && !out.is_empty() => 0..out.len(),
            _ => continue,
        };
        let at = range.start;
        let body = Body::Blocks(out.drain(range).collect());
        out.insert(at, Block { body, ..block.clone() });
    }
    out
}

/// The blocks of a passage that the assistant wrote, and the pictures they show by the names they go by.
/// `was` is what the passage takes the place of: a block that is a new version of one there keeps its id. A
/// link stays one only if it leads where `may` allows.
pub(crate) fn composed(
    piece: &Piece,
    was: &[Block],
    may: &dyn Fn(&str) -> bool,
    new_id: &mut dyn FnMut() -> String,
) -> (Vec<Block>, BTreeMap<String, Vec<u8>>) {
    let picture = |path: &str| piece.pictures.iter().find(|picture| picture.name == path);
    let mut files = |path: &str| picture(path).map(|picture| picture.bytes.clone());
    let MarkdownImport { document, assets, .. } = import_markdown(&nested(&piece.text, Vec::new()), new_id, &mut files);
    let mut blocks = document.blocks;
    keep(&mut blocks, &|kind| match kind {
        // A picture comes with the passage or not at all: nothing is fetched for it.
        BlockKind::Figure { asset, .. } => asset.is_some(),
        BlockKind::TableOfContents { .. } | BlockKind::LinkPreview { .. } => false,
        _ => true,
    });
    unlink(&mut blocks, may);
    let shown = |asset: &str| {
        let bytes = assets.get(asset)?;
        let scale = piece.pictures.iter().find(|picture| picture.bytes == *bytes)?.scale;
        let (wide, _) = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()?;
        Some((wide as f32 / PT / scale).min(WIDEST))
    };
    resize(&mut blocks, &shown);
    let mut names = BTreeMap::new();
    name_as(was, &mut blocks, &mut names);
    refer(&mut blocks, &names);
    (blocks, assets)
}

/// Shows each picture as wide as `shown` says, in its own shape.
fn resize(blocks: &mut [Block], shown: &dyn Fn(&str) -> Option<f32>) {
    for block in blocks {
        if let BlockKind::Figure { asset: Some(asset), width, height, .. } = &mut block.kind
            && let Some(wide) = shown(asset)
        {
            (*width, *height) = (wide, *height * wide / *width);
        }
        if let Body::Blocks(parts) = &mut block.body {
            resize(parts, shown);
        }
    }
}

/// Gives each block the id of the one it is a new version of. `names` is told what each was called.
fn name_as(was: &[Block], now: &mut [Block], names: &mut BTreeMap<BlockId, BlockId>) {
    let pairs = paired(was, now);
    for (block, held) in now.iter_mut().zip(pairs).filter_map(|(block, at)| Some((block, &was[at?]))) {
        names.insert(std::mem::replace(&mut block.id, held.id.clone()), held.id.clone());
        if let Body::Blocks(parts) = &mut block.body {
            name_as(held.body.blocks(), parts, names);
        }
    }
}

/// Has the references among some blocks follow what those are called now.
fn refer(blocks: &mut [Block], names: &BTreeMap<BlockId, BlockId>) {
    for block in blocks {
        match &mut block.body {
            Body::Text(runs) => {
                let now = |mark: Mark| match mark {
                    Mark::Ref(block) => Mark::Ref(names.get(&block).cloned().unwrap_or(block)),
                    mark => mark,
                };
                runs.iter_mut()
                    .for_each(|run| run.marks = std::mem::take(&mut run.marks).into_iter().map(now).collect());
            }
            Body::Blocks(parts) => refer(parts, names),
            Body::None => {}
        }
    }
}

/// The blocks that a block at the top of a document stands for: itself, or those an assistant wrote in it.
fn opened(block: &Block) -> &[Block] {
    if is_generated(block) { block.body.blocks() } else { std::slice::from_ref(block) }
}

fn is_generated(block: &Block) -> bool {
    matches!(block.kind, BlockKind::Generated(_))
}

fn reworded(held: &[Block], with: &str, may: &dyn Fn(&str) -> bool, new_id: &mut dyn FnMut() -> String) -> Vec<Block> {
    let indent = first_indent(with);
    let depth = match held.first().map(|block| &block.kind) {
        // An item that comes without the indentation it was read with stays where it was.
        Some(BlockKind::ListItem { depth, .. }) if indent == 0 => *depth,
        _ => ((indent + INDENT / 2) / INDENT) as u8,
    };
    let mut now = read(with, depth, new_id);
    unlink(&mut now, may);
    let was: Vec<Block> = held.iter().map(|block| reread(block).unwrap_or_else(|| block.clone())).collect();
    laid_over(held, &was, now)
}

/// A block in Markdown, without what Markdown cannot say.
fn written(block: &Block) -> String {
    let (mut block, mut depth) = (block.clone(), 0);
    if let BlockKind::ListItem { depth: deep, .. } = &mut block.kind {
        depth = usize::from(std::mem::take(deep));
    }
    let text = to_markdown(&Document { blocks: vec![block], ..Document::default() });
    let indent = " ".repeat(depth * INDENT);
    let line = |line: &str| if line.is_empty() { String::new() } else { format!("{indent}{line}") };
    text.trim_end_matches('\n').split('\n').map(line).collect::<Vec<_>>().join("\n")
}

/// A block as its Markdown reads back. `None` where more than formatting is lost on the way, as of a
/// picture: such a block is read and not changed.
fn reread(block: &Block) -> Option<Block> {
    fn plain(block: &Block) -> bool {
        let special = matches!(
            block.kind,
            BlockKind::Figure { .. }
                | BlockKind::Gallery { .. }
                | BlockKind::Caption
                | BlockKind::TableOfContents { .. }
                | BlockKind::LinkPreview { .. }
                | BlockKind::Unknown { .. }
        );
        !special && block.body.blocks().iter().all(plain)
    }
    fn same(a: &Block, b: &Block) -> bool {
        let (parts, others) = (a.body.blocks(), b.body.blocks());
        let list = |kind: &BlockKind| if let BlockKind::ListItem { list, .. } = kind { Some(*list) } else { None };
        discriminant(&a.kind) == discriminant(&b.kind)
            && list(&a.kind) == list(&b.kind)
            && a.plain_text().split_whitespace().eq(b.plain_text().split_whitespace())
            && parts.len() == others.len()
            && parts.iter().zip(others).all(|(a, b)| same(a, b))
    }
    if !plain(block) {
        return None;
    }
    // An empty paragraph has no Markdown. It may be written in, or taken out, all the same.
    if block.kind == BlockKind::Paragraph && block.plain_text().trim().is_empty() {
        return Some(block.clone());
    }
    let depth = if let BlockKind::ListItem { depth, .. } = block.kind { depth } else { 0 };
    let mut ids = 0..;
    let mut read = read(&written(block), depth, &mut || format!("read {}", ids.next().unwrap_or(0)));
    (read.len() == 1).then(|| read.remove(0)).filter(|read| same(block, read))
}

/// Takes out the blocks of a kind that `may` not stay, and those that held nothing else.
fn keep(blocks: &mut Vec<Block>, may: &dyn Fn(&BlockKind) -> bool) {
    blocks.retain_mut(|block| {
        let parts = !block.body.blocks().is_empty();
        if let Body::Blocks(parts) = &mut block.body {
            keep(parts, may);
        }
        let left = block.body.blocks();
        let bare = match block.kind {
            BlockKind::Gallery { .. } => left.iter().all(|part| part.kind == BlockKind::Caption),
            _ => left.is_empty(),
        };
        may(&block.kind) && !(parts && bare)
    });
}

/// The blocks that Markdown stands for, with the items of a list nested from `depth` on. Pictures are left
/// out: the assistant has none to give.
fn read(markdown: &str, depth: u8, new_id: &mut dyn FnMut() -> String) -> Vec<Block> {
    let special = |kind: &BlockKind| {
        matches!(
            kind,
            BlockKind::Figure { .. }
                | BlockKind::Gallery { .. }
                | BlockKind::Caption
                | BlockKind::TableOfContents { .. }
                | BlockKind::LinkPreview { .. }
        )
    };
    // Items that come indented hang under others that are not among them, which stand in for the while. So
    // an item that is less nested than the first finds its level.
    let indent = first_indent(markdown);
    let over = if indent == 0 { 0 } else { usize::from(depth) };
    let levels = (0..over).map(|level| indent * level / over).collect();
    let above: String = (0..over).map(|level| format!("{}- above\n", " ".repeat(level * INDENT))).collect();
    let (mut doc, _) = from_markdown(&(above + &nested(markdown, levels)), new_id);
    let mut blocks = doc.blocks.split_off(over.min(doc.blocks.len()));
    keep(&mut blocks, &|kind| !special(kind));
    for block in blocks.iter_mut().filter(|_| over == 0) {
        if let BlockKind::ListItem { depth: deep, .. } = &mut block.kind {
            *deep = deep.saturating_add(depth);
        }
    }
    blocks
}

fn indented(line: &str) -> usize {
    line.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { INDENT } else { 1 }).sum()
}

/// How far the item that Markdown begins with is indented. 0 where it begins with something else.
fn first_indent(markdown: &str) -> usize {
    let first = markdown.lines().find(|line| !line.trim().is_empty());
    first.filter(|line| is_item(line.trim_start())).map_or(0, indented)
}

/// Whether a line opens an item of a list.
fn is_item(line: &str) -> bool {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let marker = match digits {
        0 => line.starts_with(['-', '*', '+']),
        digits => line[digits..].starts_with(['.', ')']),
    };
    let rule = line.chars().filter(|c| !c.is_whitespace()).count() >= 3
        && ['-', '*'].iter().any(|mark| line.chars().all(|c| c == *mark || c.is_whitespace()));
    marker && !rule && line[digits + 1..].chars().next().is_none_or(char::is_whitespace)
}

/// Markdown with the items of its lists indented as far as each is nested, however far they were, since how
/// much a renderer asks for depends on the marker above. `levels` is how far the items over the first are indented.
fn nested(markdown: &str, mut levels: Vec<usize>) -> String {
    let (mut fence, mut blank) = (None, true);
    let mut lines = Vec::new();
    for line in markdown.lines() {
        let (text, indent) = (line.trim_start(), indented(line));
        let marks = ["```", "~~~"].into_iter().find(|marks| text.starts_with(marks));
        if fence.is_some() || marks.is_some() {
            fence = if fence.is_none() { marks } else { fence.filter(|open| marks != Some(open)) };
            lines.push(line.to_owned());
        } else if is_item(text) {
            while levels.last().is_some_and(|level| *level > indent) {
                levels.pop();
            }
            if levels.last() != Some(&indent) {
                levels.push(indent);
            }
            lines.push(format!("{}{text}", " ".repeat((levels.len() - 1) * INDENT)));
        } else {
            if blank && indent == 0 && !text.is_empty() {
                levels.clear();
            }
            lines.push(line.to_owned());
        }
        blank = text.is_empty();
    }
    lines.join("\n")
}

/// Makes plain text of the links that lead elsewhere than the author has it.
fn unlink(blocks: &mut [Block], may: &dyn Fn(&str) -> bool) {
    for block in blocks {
        match &mut block.body {
            Body::Text(runs) => {
                runs.iter_mut().for_each(|run| run.link = run.link.take().filter(|link| may(link)));
            }
            Body::Blocks(parts) => unlink(parts, may),
            Body::None => {}
        }
    }
}

/// Lays what was written over the blocks it is a new version of. `was` is each of those as its Markdown
/// said it, which tells what was changed from what Markdown never said.
fn laid_over(held: &[Block], was: &[Block], now: Vec<Block>) -> Vec<Block> {
    let pairs = paired(was, &now);
    let one = |(block, pair): (Block, Option<usize>)| match pair {
        Some(at) => over(&held[at], &was[at], block),
        None => block,
    };
    now.into_iter().zip(pairs).map(one).collect()
}

fn over(held: &Block, was: &Block, now: Block) -> Block {
    if alike(was, &now) {
        return held.clone();
    }
    let kind = match (&held.kind, &was.kind, now.kind) {
        (kind, was, now) if *was == now => kind.clone(),
        (
            BlockKind::Callout { title: own, icon, color, .. },
            BlockKind::Callout { title: said, .. },
            BlockKind::Callout { tone, title, .. },
        ) => {
            let title = if *said == title { own.clone() } else { title };
            BlockKind::Callout { tone, title, icon: icon.clone(), color: color.clone() }
        }
        (.., now) => now,
    };
    let body = match (&held.body, &was.body, now.body) {
        (Body::Text(held), Body::Text(was), Body::Text(now)) => Body::Text(worded(held, was, &now)),
        (Body::Blocks(held), Body::Blocks(was), Body::Blocks(now)) => Body::Blocks(laid_over(held, was, now)),
        (.., now) => now,
    };
    let extra = if discriminant(&held.kind) == discriminant(&kind) { held.extra.clone() } else { now.extra };
    Block { id: held.id.clone(), kind, body, lang: held.lang.clone(), page_break: held.page_break, extra }
}

/// Whether two blocks are the same but for their ids.
fn alike(a: &Block, b: &Block) -> bool {
    let (parts, others) = (a.body.blocks(), b.body.blocks());
    a.kind == b.kind
        && a.body.runs() == b.body.runs()
        && parts.len() == others.len()
        && parts.iter().zip(others).all(|(a, b)| alike(a, b))
}

/// Which of the blocks `was` each of `now` is a new version of, in order: those that share most of their
/// words, and between two of those the ones that stand in the same place.
fn paired(was: &[Block], now: &[Block]) -> Vec<Option<usize>> {
    let mut pairs = vec![None; now.len()];
    let (n, m) = (was.len(), now.len());
    // The cells of a row that keeps its columns stand for themselves.
    let cells = |blocks: &[Block]| blocks.iter().all(|block| block.kind == BlockKind::TableCell);
    if n == m && cells(was) && cells(now) {
        return (0..n).map(Some).collect();
    }
    let lead = was.iter().zip(now).take_while(|(a, b)| alike(a, b)).count();
    let tail = was[lead..].iter().rev().zip(now[lead..].iter().rev()).take_while(|(a, b)| alike(a, b)).count();
    (0..lead).for_each(|at| pairs[at] = Some(at));
    (1..=tail).for_each(|back| pairs[m - back] = Some(n - back));
    let (old, new) = (&was[lead..n - tail], &now[lead..m - tail]);

    let fits = |i: usize, j: usize| fits(&old[i], &new[j]);
    let mut anchors: Vec<(usize, usize)> = Vec::new();
    if old.len() * new.len() <= MOST {
        let (words, others): (Vec<_>, Vec<_>) = (old.iter().map(words).collect(), new.iter().map(words).collect());
        let shared = |i: usize, j: usize| match fits(i, j) {
            true => Some(shared(&words[i], &others[j])).filter(|share| *share >= RELATED),
            false => None,
        };
        // The best that can be had from each pair of places on.
        let wide = new.len() + 1;
        let mut best = vec![0.0f32; (old.len() + 1) * wide];
        for i in (0..old.len()).rev() {
            for j in (0..new.len()).rev() {
                let take = shared(i, j).map_or(0.0, |share| share + best[(i + 1) * wide + j + 1]);
                best[i * wide + j] = take.max(best[(i + 1) * wide + j]).max(best[i * wide + j + 1]);
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < old.len() && j < new.len() {
            let here = best[i * wide + j];
            if best[(i + 1) * wide + j] == here {
                i += 1;
            } else if best[i * wide + j + 1] == here {
                j += 1;
            } else {
                anchors.push((i, j));
                (i, j) = (i + 1, j + 1);
            }
        }
    }
    anchors.push((old.len(), new.len()));
    let (mut i, mut j) = (0, 0);
    for (a, b) in anchors {
        // What was worded anew from end to end is known by its place.
        if a - i == b - j {
            (0..a - i).filter(|at| fits(i + at, j + at)).for_each(|at| pairs[lead + j + at] = Some(lead + i + at));
        }
        if a < old.len() && b < new.len() {
            pairs[lead + b] = Some(lead + a);
        }
        (i, j) = (a + 1, b + 1);
    }
    pairs
}

/// Whether one block can become the other and stay the same block.
fn fits(a: &Block, b: &Block) -> bool {
    let framed = |kind: &BlockKind| matches!(kind, BlockKind::Quote | BlockKind::Callout { .. });
    let text = a.kind.shape() == BodyShape::Text && b.kind.shape() == BodyShape::Text;
    text || discriminant(&a.kind) == discriminant(&b.kind) || framed(&a.kind) && framed(&b.kind)
}

/// The words of a block and of what is in it, in order of the alphabet.
fn words(block: &Block) -> Vec<String> {
    fn gather(block: &Block, out: &mut Vec<String>) {
        out.extend(block.plain_text().split_whitespace().map(str::to_lowercase));
        block.body.blocks().iter().for_each(|part| gather(part, out));
    }
    let mut words = Vec::new();
    gather(block, &mut words);
    words.sort();
    words
}

/// How many of all the words of two blocks both have, from 0 to 1.
fn shared(a: &[String], b: &[String]) -> f32 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let (mut i, mut j, mut both) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => (i, j, both) = (i + 1, j + 1, both + 1),
        }
    }
    2.0 * both as f32 / (a.len() + b.len()) as f32
}

/// Text as it is worded now, where every word that stays keeps the formatting it has unless that was
/// changed. `was` is `held` as its Markdown said it.
fn worded(held: &[Run], was: &[Run], now: &[Run]) -> Vec<Run> {
    let text = |runs: &[Run]| runs.iter().map(|run| run.text.as_str()).collect::<String>();
    // The run that each byte of a text is in.
    let of = |runs: &[Run]| -> Vec<usize> {
        runs.iter().enumerate().flat_map(|(at, run)| std::iter::repeat_n(at, run.text.len())).collect()
    };
    let (own, said, says) = (text(held), text(was), text(now));
    let (own_runs, said_runs) = (of(held), of(was));
    let (stays, said_at) = (kept(&own, &says), kept(&said, &own));
    // A reference stands for something as a whole, so words that are left of one are only words.
    let mut left = vec![0; held.len()];
    stays.iter().flatten().for_each(|at| left[own_runs[*at]] += 1);

    let mut runs: Vec<Run> = Vec::new();
    let mut at = 0;
    let mut last = None;
    for run in now {
        for c in run.text.chars() {
            let stood = stays[at];
            let mut look = Run { text: String::new(), ..run.clone() };
            // A word that takes the place of others is in their language.
            let near = stood.or(last).and_then(|at| own_runs.get(at)).map(|at| (*at, &held[*at]));
            if let Some((index, own)) = near {
                look.lang.clone_from(&own.lang);
                if let Some(at) = stood {
                    let said = said_at[at].map(|at| &was[said_runs[at]]);
                    if said.is_some_and(|said| said.marks == run.marks && said.link == run.link) {
                        look = Run { text: String::new(), ..own.clone() };
                    } else {
                        let unsaid = |mark: &&Mark| matches!(mark, Mark::Ref(_) | Mark::Other(_));
                        look.marks.extend(own.marks.iter().filter(unsaid).cloned());
                        look.extra.clone_from(&own.extra);
                    }
                    if left[index] < own.text.len() {
                        look.marks.retain(|mark| !matches!(mark, Mark::Ref(_)));
                    }
                }
            }
            last = stood.or(last);
            at += c.len_utf8();
            match runs.last_mut() {
                Some(run)
                    if (&run.marks, &run.link, &run.lang, &run.extra)
                        == (&look.marks, &look.link, &look.lang, &look.extra) =>
                {
                    run.text.push(c);
                }
                _ => runs.push(Run { text: c.into(), ..look }),
            }
        }
    }
    runs
}

/// Where in `a` each byte of `b` stands that is of a word both have.
fn kept(a: &str, b: &str) -> Vec<Option<usize>> {
    let mut places = vec![None; b.len()];
    let (mut from, mut to) = (0, 0);
    let end = [(a.len()..a.len(), b.len()..b.len())];
    for (gone, came) in compare::changes(a, b).into_iter().chain(end) {
        (to..came.start).zip(from..gone.start).for_each(|(at, stood)| places[at] = Some(stood));
        (from, to) = (gone.end, came.end);
    }
    places
}

#[cfg(test)]
mod tests {
    use super::*;
    use letters_model::BlockId;

    fn held(markdown: &str) -> Vec<Block> {
        let mut ids = 0..;
        from_markdown(markdown, &mut || format!("b{}", ids.next().unwrap_or(0))).0.blocks
    }

    fn revise(held: &[Block], with: &str) -> Vec<Block> {
        let mut ids = 0..;
        revised(held, with, &|link| link.ends_with("known"), &mut || format!("new{}", ids.next().unwrap_or(0)))
    }

    fn markdown(blocks: Vec<Block>) -> String {
        to_markdown(&Document { blocks, ..Document::default() })
    }

    fn ids(blocks: &[Block]) -> Vec<&str> {
        blocks.iter().map(|block| block.id.as_str()).collect()
    }

    #[test]
    fn a_document_is_read_block_by_block() {
        let doc = Document {
            blocks: held("# Roof\n\nThe **quote**.\n\n- One\n  - Two\n\n![A roof](https://a.example/r.png)"),
            ..Document::default()
        };
        let read = passages(&doc);
        let told: Vec<_> = read.iter().map(|passage| (passage.text.as_str(), passage.heading, passage.fixed)).collect();
        assert_eq!(
            told[..4],
            [
                ("# Roof", Some(1), false),
                ("The **quote**.", None, false),
                ("- One", None, false),
                ("    - Two", None, false),
            ]
        );
        assert!(told[4].2, "a picture is not for the assistant to change");
    }

    #[test]
    fn what_was_read_and_comes_back_changes_nothing() {
        let texts = [
            "The **quote** covers ==the slates==, <u>see</u> [the site](https://a.example/new).",
            "> [!WARNING]\n> Mind the gutter.\n>\n> - Twice",
            "| Item | Cost |\n|---|---:|\n| Slates | 4,100 |\n| Lead | |",
            "```rust\nfn main() {\n\n    - 1;\n}\n```",
            "1. One\n   - Two\n     - [ ] Three\n2. Four",
            "$$\nx^2 + 1\n$$",
            "One\\\ntwo * three_four_ 1\\. five",
        ];
        for text in texts {
            let blocks = held(text);
            let doc = Document { blocks: blocks.clone(), ..Document::default() };
            let said: Vec<String> = passages(&doc).into_iter().map(|passage| passage.text).collect();
            let list = matches!(blocks[0].kind, BlockKind::ListItem { .. });
            let may = |_: &str| true;
            let now = revised(&blocks, &said.join(if list { "\n" } else { "\n\n" }), &may, &mut || "new".into());
            assert_eq!(now, blocks, "{text}");
        }
    }

    #[test]
    fn a_change_keeps_the_blocks_it_words_anew() {
        // What stood there, what it is to read, the blocks that stay, and how it then reads.
        let cases = [
            ("The quote is firm.", "The quote stands.", vec!["b0"], "The quote stands.\n"),
            ("The quote.", "## The quote", vec!["b0"], "## The quote\n"),
            ("Old words.", "Wholly new.\n\nAnd more.", vec!["new0", "new1"], "Wholly new.\n\nAnd more.\n"),
            ("One a b.\n\nTwo c d.", "Two c e.", vec!["b1"], "Two c e.\n"),
            (
                "One a b.\n\nTwo c d.",
                "One a b.\n\nBetween.\n\nTwo c d.",
                vec!["b0", "new1", "b1"],
                "One a b.\n\nBetween.\n\nTwo c d.\n",
            ),
            ("A quote.", "", vec![], ""),
        ];
        for (was, with, stay, reads) in cases {
            let now = revise(&held(was), with);
            assert_eq!(ids(&now), stay, "{was} -> {with}");
            assert_eq!(markdown(now), reads);
        }
    }

    #[test]
    fn what_an_assistant_wrote_before_stays_marked() {
        let made = |inside: &str| Block {
            body: Body::Blocks(held(inside)),
            ..Block::new("made", BlockKind::Generated(Box::default()))
        };
        let above = Block::text("above", BlockKind::Paragraph, "Above.");
        // The blocks that change, what they are to read, and what then stands at the top and in the block.
        let cases = [
            (vec![made("One a b.\n\nTwo c d.")], "One a b c.\n\nTwo c d.", vec!["made"], vec!["b0", "b1"]),
            (vec![made("One a b.")], "Wholly new.\n\nAnd more.", vec!["made"], vec!["new0", "new1"]),
            (vec![above, made("One a b.")], "Above.\n\nOne a c.", vec!["above", "made"], vec!["b0"]),
            (vec![made("One a b.")], "", vec![], vec![]),
        ];
        for (was, with, top, inside) in cases {
            let now = revise(&was, with);
            assert_eq!(ids(&now), top, "{with:?}");
            assert_eq!(now.last().map_or(vec![], |last| ids(last.body.blocks())), inside, "{with:?}");
            let read = passages(&Document { blocks: now, ..Document::default() });
            assert_eq!(read.iter().map(|passage| passage.text.as_str()).collect::<Vec<_>>().join("\n\n"), with);
        }
    }

    #[test]
    fn items_of_a_list_stay_as_deep_as_they_were() {
        let list = held("- One\n  - Two\n  - Three");
        let cases = [
            ("- Two or so", vec![1]),
            ("    - Two or so", vec![1]),
            ("    - Two or so\n        - Deeper", vec![1, 2]),
            ("  - Two or so\n- Out", vec![1, 0]),
        ];
        for (with, depths) in cases {
            let now = revise(&list[1..2], with);
            let depth = |block: &Block| if let BlockKind::ListItem { depth, .. } = block.kind { depth } else { 9 };
            assert_eq!(now.iter().map(depth).collect::<Vec<_>>(), depths, "{with}");
        }
        // Whatever marker is over it, an item is nested as it was written.
        let now = revise(&[], "1. One\n  - Two\n2. Three");
        assert_eq!(now.len(), 3);
        assert!(matches!(now[1].kind, BlockKind::ListItem { depth: 1, .. }));
    }

    #[test]
    fn words_that_stay_keep_what_markdown_cannot_say() {
        let mut block = held("See the quote and the roof.").remove(0);
        let run = |text: &str, marks: &[Mark], lang: Option<&str>| Run {
            text: text.into(),
            marks: marks.iter().cloned().collect(),
            lang: lang.map(Into::into),
            ..Run::default()
        };
        let figure = Mark::Ref(BlockId::new("f"));
        block.body = Body::Text(vec![
            run("See ", &[], None),
            run("Figure 2", std::slice::from_ref(&figure), None),
            run(" and ", &[], None),
            run("le toit", &[], Some("fr")),
            run(".", &[], None),
        ]);
        block.page_break = true;
        let now = revise(&[block.clone()], "Look at Figure 2 and **le toit**.");
        assert!(now[0].page_break);
        let find = |blocks: &[Block], text: &str| {
            blocks[0].body.runs().iter().find(|run| run.text.contains(text)).cloned().expect(text)
        };
        assert_eq!(find(&now, "Figure 2"), run("Figure 2", std::slice::from_ref(&figure), None));
        assert_eq!(find(&now, "le toit"), run("le toit", &[Mark::Bold], Some("fr")));
        let now = revise(&[block], "See Figure 3 and le toit.");
        assert_eq!(find(&now, "Figure").marks.len(), 0, "a part of a reference is only words");
    }

    #[test]
    fn a_table_keeps_the_rows_that_stay() {
        let table = held("| Item | Cost |\n|---|---:|\n| Slates | 4,100 |\n| Lead flashing | 380 |");
        let rows = |blocks: &[Block]| blocks[0].body.blocks().iter().map(|row| row.id.clone()).collect::<Vec<_>>();
        let was = rows(&table);
        let now = revise(&table, "| Item | Cost |\n|---|---:|\n| Lead flashing | 420 |\n| Total | 420 |");
        let is = rows(&now);
        assert_eq!((now[0].id.clone(), &is[0], &is[1]), (table[0].id.clone(), &was[0], &was[2]));
        assert!(!was.contains(&is[2]));
    }

    #[test]
    fn it_brings_in_no_links_or_pictures_of_its_own() {
        let now = revise(
            &[],
            "[Ours](https://a.example/known), [theirs](https://b.example/x).\n\n![x](https://b.example/x.png)",
        );
        assert_eq!(markdown(now), "[Ours](https://a.example/known), theirs.\n");
    }
}
