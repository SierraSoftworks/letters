//! What words mean, as the editor in a browser asks the server: an entry, the words a misspelt one may
//! be, and what is refused.

mod common;

use axum::http::{Method, StatusCode};
use common::{Browser, Raw, Server};
use letters_api::paths;
use letters_lookup::{Entry, Match};

async fn asked(browser: &mut Browser, path: &str) -> Raw {
    browser.send(Method::GET, path, "", Vec::new(), &[]).await
}

#[tokio::test]
async fn anyone_is_told_what_a_word_means_and_how_it_is_said() {
    let server = Server::new("lookup-entry");
    // Nobody is signed in: a link's visitor looks words up too.
    let mut anyone = server.visitor();
    assert_eq!(asked(&mut anyone, paths::LOOK_UP).await.json::<Vec<String>>(), ["en"]);

    // The word, and the word its entry is of. `None` where the dictionary has none.
    let cases =
        [("volatile", Some("volatile")), ("Ran", Some("run")), ("ice cream", Some("ice cream")), ("zzxqjv", None)];
    for (word, of) in cases {
        let told = asked(&mut anyone, &paths::look_up_entry(word, false)).await;
        assert_eq!(told.status, StatusCode::OK, "{word}");
        let entry = told.json::<Option<Entry>>();
        assert_eq!(entry.as_ref().map(|entry| entry.word.as_str()), of, "{word}");
        assert!(entry.is_none_or(|entry| entry.groups.iter().all(|group| !group.meanings.is_empty())), "{word}");
    }
    // A word that is said otherwise in Britain is answered as it was asked for.
    let mut said = Vec::new();
    for british in [false, true] {
        let entry = asked(&mut anyone, &paths::look_up_entry("schedule", british)).await.json::<Option<Entry>>();
        said.push(entry.and_then(|entry| entry.groups.into_iter().find_map(|group| group.said)));
    }
    assert!(said[0].is_some() && said[1].is_some() && said[0] != said[1], "{said:?}");
}

#[tokio::test]
async fn a_word_is_found_however_it_was_spelt() {
    let server = Server::new("lookup-matches");
    let mut anyone = server.visitor();
    for (typed, word) in [("volat", "volatile"), ("nesesary", "necessary"), ("fenomenon", "phenomenon")] {
        let found = asked(&mut anyone, &paths::look_up_matches(typed)).await.json::<Vec<Match>>();
        assert!(found.iter().take(5).any(|found| found.word == word), "{typed}: {found:?}");
        assert!(found.len() <= 12 && found.iter().all(|found| !found.meaning.is_empty()), "{typed}: {found:?}");
    }
    assert!(asked(&mut anyone, &paths::look_up_matches("zzxqjv")).await.json::<Vec<Match>>().is_empty());
}

#[tokio::test]
async fn what_is_no_word_of_english_is_not_searched_for() {
    let server = Server::new("lookup-refused");
    let mut anyone = server.visitor();
    let long = "a".repeat(65);
    let refused = [
        "/api/v1/lookup/de/entry/Haus".to_owned(),
        "/api/v1/lookup/de/matches/Haus".to_owned(),
        paths::look_up_entry(&long, false),
        paths::look_up_matches(&long),
    ];
    for path in refused {
        assert_eq!(asked(&mut anyone, &path).await.status, StatusCode::NOT_FOUND, "{path}");
    }
}
