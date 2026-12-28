//! What words mean, for the editor in a browser.
//!
//! The editor's dictionary is some megabytes that a browser would fetch before the first word could be
//! looked up. The server has it compiled in, so the page asks here for one entry or one list of matches
//! at a time. Like the spelling dictionaries, the answers are anyone's to have: they say nothing of a
//! document, and a link's visitor has no session to be known by.

use axum::extract::Path;
use axum::http::StatusCode;
use axum::http::header::CACHE_CONTROL;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use letters_api::paths;
use letters_lookup::{Accent, english};

use crate::Shared;

/// What is asked about is a word or a few: nothing longer is searched for.
const LONGEST: usize = 64;
/// How many matches a search is answered with: what the editor lists.
const MATCHES: usize = 12;
/// The words change only with the server's build, so a browser may keep an answer for a day.
const KEPT: &str = "public, max-age=86400";

pub fn routes() -> Router<Shared> {
    Router::new()
        .route(paths::LOOK_UP, get(languages))
        .route("/api/v1/lookup/{language}/entry/{word}", get(entry))
        .route("/api/v1/lookup/{language}/matches/{typed}", get(matches))
}

async fn languages() -> Json<Vec<&'static str>> {
    Json(if english().is_some() { vec!["en"] } else { Vec::new() })
}

/// Whether `language` is English, and how it is spoken there.
fn accent(language: &str) -> Option<Accent> {
    let mut parts = language.split('-');
    let english = parts.next().is_some_and(|language| language.eq_ignore_ascii_case("en"));
    english.then(|| Accent::of(parts.next().map(str::to_ascii_uppercase).as_deref()))
}

/// Answers with what `find` reads from the words, off the threads that serve everyone else: the first
/// search of a server unpacks the sounds of every word.
async fn answer<T: serde::Serialize + Send + 'static>(
    language: String,
    asked: String,
    find: impl FnOnce(&'static letters_lookup::Lexicon, Accent, &str) -> T + Send + 'static,
) -> Response {
    let (Some(accent), Some(words)) = (accent(&language), english()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if asked.chars().count() > LONGEST {
        return StatusCode::NOT_FOUND.into_response();
    }
    match tokio::task::spawn_blocking(move || find(words, accent, &asked)).await {
        Ok(found) => ([(CACHE_CONTROL, KEPT)], Json(found)).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn entry(Path((language, word)): Path<(String, String)>) -> Response {
    answer(language, word, |words, accent, word| words.entry(word, accent)).await
}

async fn matches(Path((language, typed)): Path<(String, String)>) -> Response {
    answer(language, typed, |words, _, typed| words.matches(typed, MATCHES)).await
}
