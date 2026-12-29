//! Lookups against the bundled English words.

use letters_lookup::{Accent, Entry, Lexicon, LexiconError, english};

/// The words listed for what was typed.
fn matches(typed: &str) -> Vec<String> {
    english().unwrap().matches(typed, 7).into_iter().map(|found| found.word).collect()
}

fn entry(word: &str) -> Entry {
    english().unwrap().entry(word, Accent::American).unwrap_or_else(|| panic!("no entry for {word}"))
}

#[test]
fn a_word_has_meanings_by_kind_with_how_it_is_said() {
    let volatile = entry("volatile");
    assert_eq!(volatile.word, "volatile");
    assert!(volatile.said().is_some_and(|said| said.contains('v')));
    let adjectives = volatile.groups.iter().find(|group| group.kind == "adj").expect("an adjective");
    assert!(adjectives.meanings.iter().any(|meaning| meaning.definition.contains("chang")));
    assert!(volatile.groups.iter().any(|group| group.kind == "noun"));
}

#[test]
fn meanings_come_with_synonyms_and_antonyms_but_not_the_word_itself() {
    let happy = entry("happy");
    let all = || happy.groups.iter().flat_map(|group| &group.meanings);
    assert!(all().any(|meaning| meaning.antonyms.iter().any(|word| word == "unhappy")));
    assert!(all().any(|meaning| !meaning.synonyms.is_empty()));
    assert!(all().all(|meaning| !meaning.synonyms.iter().any(|word| word == "happy")));
    assert!(entry("big").groups.iter().flat_map(|g| &g.meanings).any(|m| m.synonyms.iter().any(|w| w == "large")));
}

#[test]
fn a_word_is_found_however_it_is_written() {
    for (asked, word, was_form) in [
        ("Volatile", "volatile", false),
        (" volatile ", "volatile", false),
        ("ice cream", "ice cream", false),
        ("ran", "run", true),
        ("Ran", "run", true),
        ("mice", "mouse", true),
        ("houses", "house", true),
        ("jogged", "jog", true),
        ("hoping", "hope", true),
        ("copies", "copy", true),
        ("happier", "happy", true),
        ("writer's", "writer", true),
    ] {
        let found = entry(asked);
        assert_eq!(found.word, word, "asked for {asked}");
        assert_eq!(found.asked.is_some(), was_form, "asked for {asked}");
    }
}

#[test]
fn a_form_that_is_a_word_of_its_own_names_the_other_word() {
    let saw = entry("saw");
    assert_eq!(saw.word, "saw");
    assert!(saw.also.iter().any(|word| word == "see"));
}

#[test]
fn a_word_of_grammar_is_itself_and_not_a_form_of_a_shorter_word() {
    for (asked, kind, means) in [
        ("his", "det", "belonging"),
        ("its", "det", "belonging"),
        ("hers", "pron", "belonging"),
        ("this", "det", "near"),
        ("the", "det", "known"),
        ("because", "conj", "reason"),
        ("It", "pron", "mentioned"),
        ("us", "pron", "speaking"),
        ("can", "verb", "able"),
        ("of", "prep", "part"),
    ] {
        let found = entry(asked);
        assert_eq!(found.word.to_lowercase(), asked.to_lowercase(), "asked for {asked}");
        assert!(found.asked.is_none(), "asked for {asked}");
        let first = &found.groups[0];
        assert_eq!(first.kind, kind, "asked for {asked}");
        assert!(first.meanings[0].definition.contains(means), "{asked}: {}", first.meanings[0].definition);
        assert!(!found.also.iter().any(|word| word == "hi" || word == "IT"), "{asked}: {:?}", found.also);
    }
    // The other meanings of such a word stay, after its grammar.
    assert!(entry("can").groups.iter().any(|group| group.kind == "noun"));
}

#[test]
fn an_ending_does_not_make_a_word_a_form_of_an_abbreviation() {
    for (asked, word, not) in [("was", "be", "WA"), ("has", "have", "HA"), ("does", "do", "DOE"), ("are", "are", "Be")]
    {
        let found = entry(asked);
        assert_eq!(found.word, word, "asked for {asked}");
        assert!(!found.also.iter().any(|other| other == not), "{asked}: {:?}", found.also);
    }
    assert!(entry("are").also.iter().any(|word| word == "be"));
    assert!(entry("CDs").word.eq_ignore_ascii_case("cd"));
    assert_eq!(entry("Americans").word, "American");
}

#[test]
fn a_word_is_spelt_right_only_as_its_entry_is_written() {
    for (word, right) in [
        ("susurration", true),
        ("Susurration", true),
        ("SUSURRATION", true),
        ("susurrations", true),
        ("susurration\u{2019}s", true),
        ("volatile", true),
        // Not a word, however close to one.
        ("sussuration", false),
        // A typing slip that an ending would explain away: "writ" doubled before "-ing".
        ("writting", false),
        // An abbreviation or a name in small letters.
        ("nasa", false),
        ("london", false),
        ("London", true),
        // Short words are where a slip is likeliest to be some other word.
        ("cgs", false),
        ("", false),
    ] {
        assert_eq!(english().unwrap().spells(word), right, "{word:?}");
    }
}

#[test]
fn a_word_said_two_ways_is_given_in_the_accent_asked_for() {
    let lexicon = english().unwrap();
    let american = lexicon.entry("schedule", Accent::American).unwrap();
    let british = lexicon.entry("schedule", Accent::British).unwrap();
    assert!(american.said().is_some());
    assert_ne!(american.said(), british.said());
    assert_eq!(Accent::of(Some("GB")), Accent::British);
    assert_eq!(Accent::of(None), Accent::American);
}

#[test]
fn words_the_dictionary_lacks_have_no_entry() {
    let lexicon = english().unwrap();
    for asked in ["", "   ", "doomscroll", "xyzzyq", "the quick brown fox"] {
        assert!(lexicon.entry(asked, Accent::American).is_none(), "{asked:?}");
        assert!(!lexicon.knows(asked), "{asked:?}");
    }
    assert!(lexicon.knows("volatile") && lexicon.knows("mice"));
}

#[test]
fn typing_lists_the_words_that_start_with_it() {
    let found = matches("volat");
    assert!(found.len() <= 7);
    assert!(found.iter().any(|word| word == "volatile"), "{found:?}");
    assert_eq!(matches("run")[0], "run");
    assert_eq!(matches("ran")[0], "run", "a form lists its word first");
    let listed = english().unwrap().matches("volatile", 7);
    assert!(listed[0].meaning.len() > 10, "a listed word says what it means: {listed:?}");
}

#[test]
fn a_word_misspelt_or_written_as_it_sounds_is_still_found() {
    for (typed, meant) in [
        ("nesesary", "necessary"),
        ("skedule", "schedule"),
        ("fenomenon", "phenomenon"),
        ("prekarius", "precarious"),
        ("biznis", "business"),
        ("nolej", "knowledge"),
        ("butiful", "beautiful"),
        ("tedius", "tedious"),
        ("enuf", "enough"),
        ("ocasion", "occasion"),
        ("frugle", "frugal"),
        ("recieve", "receive"),
        ("definately", "definitely"),
    ] {
        let found = matches(typed);
        assert!(found.iter().any(|word| word == meant), "{typed} gave {found:?}");
    }
}

#[test]
fn nothing_is_listed_for_nothing_like_a_word() {
    for typed in ["", "  ", "xq", "zzxqjv"] {
        assert_eq!(matches(typed), Vec::<String>::new(), "{typed:?}");
    }
}

#[test]
fn an_entry_survives_being_sent() {
    let sent = serde_json::to_string(&entry("slate")).unwrap();
    assert_eq!(serde_json::from_str::<Entry>(&sent).unwrap(), entry("slate"));
}

#[test]
fn bytes_that_are_not_words_are_refused_and_damage_gives_no_entry() {
    let whole = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/data/en.lookup")).unwrap();
    assert_eq!(Lexicon::read(b"not words".to_vec()).err(), Some(LexiconError::Format));
    assert_eq!(Lexicon::read(whole[..40].to_vec()).err(), Some(LexiconError::Damaged));
    assert_eq!(Lexicon::read(whole[..whole.len() / 2].to_vec()).err(), Some(LexiconError::Damaged));
    // Damage inside the words is met by the lookups that reach it, which answer as for a word they lack.
    let mut damaged = whole.clone();
    let end = damaged.len();
    damaged[end / 4..].fill(0x5a);
    if let Ok(lexicon) = Lexicon::read(damaged) {
        let _ = lexicon.entry("volatile", Accent::American);
        let _ = lexicon.matches("volat", 7);
    }
}
