//! Two texts compared word by word: where they differ, and what turns one into the other.

use std::ops::Range;

/// The most pairs of words that are compared one by one. Longer texts are compared by their ends alone.
const MOST: usize = 1 << 20;

/// A text cut into its words and what stands between them: each run of letters and digits, each run of
/// white space, and every other character by itself.
fn tokens_of(text: &str) -> Vec<Range<usize>> {
    #[derive(PartialEq)]
    enum Sort {
        Word,
        Space,
        Other,
    }
    let sort = |c: char| match c {
        c if c.is_alphanumeric() || c == '\'' || c == '\u{2019}' => Sort::Word,
        c if c.is_whitespace() => Sort::Space,
        _ => Sort::Other,
    };
    let mut tokens: Vec<Range<usize>> = Vec::new();
    let mut last = Sort::Other;
    for (at, c) in text.char_indices() {
        let this = sort(c);
        match tokens.last_mut() {
            Some(token) if this == last && this != Sort::Other => token.end = at + c.len_utf8(),
            _ => tokens.push(at..at + c.len_utf8()),
        }
        last = this;
    }
    tokens
}

/// The stretches of each of two texts that the other does not have, word by word. Stretches that only
/// white space parts are one, and none begins or ends with white space.
pub fn words(a: &str, b: &str) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    let (cut_a, cut_b) = (tokens_of(a), tokens_of(b));
    let (same_a, same_b) = alike((a, &cut_a), (b, &cut_b));
    (stretches(a, &cut_a, &same_a), stretches(b, &cut_b, &same_b))
}

/// What to put where in `a` for it to read as `b`: stretches of `a` with the stretch of `b` that takes
/// the place of each, in order. Words that both have stay out of it, and changes that only white space
/// parts are one.
pub fn changes(a: &str, b: &str) -> Vec<(Range<usize>, Range<usize>)> {
    let (cut_a, cut_b) = (tokens_of(a), tokens_of(b));
    let (same_a, same_b) = alike((a, &cut_a), (b, &cut_b));
    let start = |cut: &[Range<usize>], text: &str, at: usize| cut.get(at).map_or(text.len(), |token| token.start);
    let mut found: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < cut_a.len() || j < cut_b.len() {
        let differ = |same: &[bool], from: usize| same[from..].iter().take_while(|same| !**same).count();
        let (n, m) = (differ(&same_a, i), differ(&same_b, j));
        if n + m == 0 {
            (i, j) = (i + 1, j + 1);
            continue;
        }
        let gone = start(&cut_a, a, i)..start(&cut_a, a, i + n);
        let came = start(&cut_b, b, j)..start(&cut_b, b, j + m);
        match found.last_mut() {
            Some((last, put)) if a[last.end..gone.start].trim().is_empty() => {
                (last.end, put.end) = (gone.end, came.end);
            }
            _ => found.push((gone, came)),
        }
        (i, j) = (i + n, j + m);
    }
    found
}

/// Which tokens of each of two texts stand in the longest run of words that both keep in order.
fn alike((a, cut_a): (&str, &[Range<usize>]), (b, cut_b): (&str, &[Range<usize>])) -> (Vec<bool>, Vec<bool>) {
    let (of_a, of_b) = (|i: usize| &a[cut_a[i].clone()], |i: usize| &b[cut_b[i].clone()]);
    let (long_a, long_b) = (cut_a.len(), cut_b.len());
    // What the two start and end with alike is no part of the search.
    let lead = (0..long_a.min(long_b)).take_while(|i| of_a(*i) == of_b(*i)).count();
    let most = long_a.min(long_b) - lead;
    let tail = (1..=most).take_while(|i| of_a(long_a - i) == of_b(long_b - i)).count();
    let (n, m) = (long_a - lead - tail, long_b - lead - tail);
    let (mut same_a, mut same_b) = (vec![false; long_a], vec![false; long_b]);
    same_a[..lead].fill(true);
    same_b[..lead].fill(true);
    same_a[long_a - tail..].fill(true);
    same_b[long_b - tail..].fill(true);
    if n > 0 && m > 0 && n.saturating_mul(m) <= MOST {
        // The longest run of words that both keep in order, by its length from each pair of places on.
        let mut longest = vec![0u32; (n + 1) * (m + 1)];
        let at = |i: usize, j: usize| i * (m + 1) + j;
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                longest[at(i, j)] = match of_a(lead + i) == of_b(lead + j) {
                    true => longest[at(i + 1, j + 1)] + 1,
                    false => longest[at(i + 1, j)].max(longest[at(i, j + 1)]),
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n && j < m {
            if of_a(lead + i) == of_b(lead + j) {
                (same_a[lead + i], same_b[lead + j]) = (true, true);
                (i, j) = (i + 1, j + 1);
            } else if longest[at(i + 1, j)] >= longest[at(i, j + 1)] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    (same_a, same_b)
}

/// The stretches of a text made of the tokens that are not `same`, joined over white space.
fn stretches(text: &str, tokens: &[Range<usize>], same: &[bool]) -> Vec<Range<usize>> {
    let space = |token: &&Range<usize>| text[(*token).clone()].chars().all(char::is_whitespace);
    let mut found: Vec<Range<usize>> = Vec::new();
    // Whether nothing but white space has come since the last stretch, which then goes on.
    let mut open = false;
    for (token, same) in tokens.iter().zip(same).filter(|(token, _)| !space(token)) {
        match (*same, found.last_mut()) {
            (false, Some(last)) if open => last.end = token.end,
            (false, _) => found.push(token.clone()),
            (true, _) => {}
        }
        open = !*same;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_words_that_differ_are_found_in_each_text() {
        let cases = [
            // (one text, the other, what only the first has, what only the second has)
            (
                "start on 10 March.",
                "start once the scaffold is up.",
                vec!["on 10 March"],
                vec!["once the scaffold is up"],
            ),
            ("one two three", "one three", vec!["two"], vec![]),
            ("one three", "one two three", vec![], vec!["two"]),
            (
                "up for three weeks. Gutters",
                "up until repointed. Gutters",
                vec!["for three weeks"],
                vec!["until repointed"],
            ),
            ("a b c d", "a x c y", vec!["b", "d"], vec!["x", "y"]),
            ("same text", "same text", vec![], vec![]),
            ("", "all of it", vec![], vec!["all of it"]),
            ("caf\u{e9} cr\u{e8}me", "caf\u{e9} noir", vec!["cr\u{e8}me"], vec!["noir"]),
            ("it's here", "its here", vec!["it's"], vec!["its"]),
        ];
        for (a, b, only_a, only_b) in cases {
            let (gone, came) = words(a, b);
            let read = |text: &'static str, found: Vec<Range<usize>>| -> Vec<&str> {
                found.into_iter().map(|range| &text[range]).collect()
            };
            assert_eq!((read(a, gone), read(b, came)), (only_a, only_b), "{a:?} against {b:?}");
        }
    }

    #[test]
    fn a_text_takes_only_the_changes_that_make_it_read_as_another() {
        let cases = [
            // (a text, what it is to read as, how many places change)
            ("The slates are loose.", "The slates are loose.", 0),
            ("The slates are loose.", "The slates have come loose.", 1),
            ("a b c d", "a x c y", 2),
            ("one two three", "one three", 1),
            ("", "all of it", 1),
            ("all of it", "", 1),
            ("caf\u{e9}, cr\u{e8}me", "th\u{e9}, cr\u{e8}me br\u{fb}l\u{e9}e", 2),
        ];
        for (from, to, places) in cases {
            let changes = changes(from, to);
            let mut text = from.to_owned();
            changes.iter().rev().for_each(|(gone, came)| text.replace_range(gone.clone(), &to[came.clone()]));
            assert_eq!((text.as_str(), changes.len()), (to, places), "{from:?} to {to:?}");
        }
    }

    #[test]
    fn texts_too_long_to_compare_word_by_word_differ_between_what_they_share_at_their_ends() {
        let middle = |word: &str| vec![word; 1100].join(" ");
        let (a, b) = (format!("first {} last", middle("one")), format!("first {} last", middle("two")));
        let (gone, came) = words(&a, &b);
        let whole = |text: &str| Some(6..text.len() - 5);
        assert_eq!((gone.len(), gone.first().cloned()), (1, whole(&a)));
        assert_eq!((came.len(), came.first().cloned()), (1, whole(&b)));
    }
}
