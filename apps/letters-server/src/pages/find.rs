//! The page of what a search found, and what the search box asks for while it is used.
//!
//! The page comes with what names answered. What documents say is looked through after it: a script reads
//! [`INSIDE`] as it is written, a line for each thing to show, and a browser that runs none asks for the
//! page with the look already made.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::atomic::AtomicBool;

use axum::Json;
use axum::body::Body as Sent;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
use axum::response::{IntoResponse, Response};
use letters_api::{Query as Typed, paths};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use yew::ServerRenderer;

use super::view::{At, Body, Hit, Piece, PieceProps, Results, Shown};
use super::{Visitor, page, refused, row, send};
use crate::Shared;
use crate::api::blocking;
use crate::error::Answer;
use crate::search::{A_WHILE, Ended, Reached, Told, marked_name, named, offers};

/// A page: what a search found. `q` is what was typed in the box.
pub const SEARCH_PAGE: &str = "/search";
/// What a look inside documents finds, written as it is found.
pub const INSIDE: &str = "/search/inside";
/// What the search box offers for a filter's value.
pub const SUGGEST: &str = "/search/suggest";
/// The name of what was typed, in the address of a search and of a document that opens at what was found.
pub const FIND: &str = "q";

#[derive(Default, Deserialize)]
pub struct Sought {
    #[serde(default)]
    q: String,
    /// Asks for the page with the look inside documents made, by a browser that runs no script.
    #[serde(default)]
    inside: Option<String>,
    /// How many documents an earlier look read, which this one goes on from.
    #[serde(default)]
    from: usize,
    /// How many documents that look found, so the last sentence counts them all.
    #[serde(default)]
    found: usize,
}

/// The address of a search for `typed`, with more asked of it.
fn address(page: &str, typed: &str, more: &str) -> String {
    format!("{page}?{FIND}={}{more}", paths::segment(typed))
}

fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{} {many}", thousands(n)) }
}

/// A count as it is read: 3,006.
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut said = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            said.push(',');
        }
        said.push(digit);
    }
    said
}

/// How a search stands, in a sentence or two. `names` is how many names answered, where names were
/// asked, and `inside` is how many more documents said the words, of how many read, of how many there are.
fn standing(words: &str, names: Option<usize>, inside: Option<(usize, usize, usize)>) -> String {
    let by_name = names.map(|names| match names {
        0 => "No name matches".to_owned(),
        names => count(names, "name matches", "names match"),
    });
    let Some((found, at, of)) = inside else {
        return by_name.map(|said| format!("{said}.")).unwrap_or_default();
    };
    let it = format!("“{words}”");
    let said = match (found, names) {
        (0, Some(0)) => format!("no document mentions {it}"),
        (0, Some(_)) => format!("no other document mentions {it}"),
        (0, None) => format!("No document mentions {it}"),
        (found, Some(0) | None) => format!("{} {it}", count(found, "document mentions", "documents mention")),
        (found, Some(_)) => format!("{} {it}", count(found, "more document mentions", "more documents mention")),
    };
    let looked = match at == of {
        true => format!("Looked inside {}.", count(of, "document", "documents")),
        false => format!("Looked inside {} of {} so far.", thousands(at), count(of, "document", "documents")),
    };
    match by_name {
        Some(by_name) if names == Some(0) && found > 0 => format!("{by_name}, but {said}. {looked}"),
        Some(by_name) => format!("{by_name}, and {said}. {looked}"),
        None => format!("{said}. {looked}"),
    }
}

/// The row of something a search found.
fn found(reached: &Reached, hit: Hit, now: u64) -> super::view::Row {
    let mut row = row(reached.entry.clone(), Some(reached.place.clone()), now);
    row.found = Some(hit);
    row
}

/// What `typed` finds by name for `who`, and whether documents are to be read for it.
fn by_name(typed: &str, all: &[Reached], now: u64) -> (Typed, Vec<super::view::Row>, HashSet<String>) {
    let query = Typed::parse(typed);
    let words = query.named();
    let names = named(&query, all);
    let hit = |reached: &Reached| Hit {
        key: reached.key(),
        name: marked_name(&reached.entry.name, &words),
        ..Hit::default()
    };
    let rows = names.iter().map(|reached| found(reached, hit(reached), now)).collect();
    let keys = names.iter().map(|reached| reached.key()).collect();
    (query, rows, keys)
}

pub async fn search(State(app): State<Shared>, Visitor(who): Visitor, Query(asked): Query<Sought>) -> Response {
    let typed = asked.q.trim().to_owned();
    // A browser that runs no script waits here for the look it asked for, as the script waits for its own.
    let turn = match asked.inside {
        Some(_) => Some(app.searches.turn(&who.person.id).await),
        None => None,
    };
    let shown = blocking({
        let (app, who, typed) = (app.clone(), who.clone(), typed.clone());
        move || {
            let (all, now) = (app.everything(&who), app.now());
            let (query, mut rows, _) = by_name(&typed, &all, now);
            let (words, said) = (query.said().join(" "), query.said());
            let names = query.names().then_some(rows.len());
            let named = rows.len();
            let reads = !said.is_empty();
            let (mut status, mut stream, mut more, mut nothing) = (standing(&words, names, None), None, None, false);
            match turn {
                Some(turn) if reads => {
                    let mut found = 0;
                    let ended = app.look(&who, &query, &all, asked.from, (A_WHILE, &turn.stop), |told| {
                        match told {
                            Told::Started { .. } | Told::Looked(_) => {}
                            Told::Found(reached, passage, _) => {
                                let key = reached.key();
                                let hit = Hit {
                                    key: key.clone(),
                                    find: words.clone(),
                                    passage: Some(passage),
                                    ..Hit::default()
                                };
                                // A row found by its name says what its document says as well.
                                match rows.iter_mut().find(|row| row.found.as_ref().is_some_and(|hit| hit.key == key)) {
                                    Some(row) => {
                                        let name = row.found.take().map(|hit| hit.name).unwrap_or_default();
                                        row.found = Some(Hit { name, ..hit });
                                    }
                                    None => {
                                        found += 1;
                                        rows.push(self::found(&reached, hit, now));
                                    }
                                }
                            }
                        }
                        true
                    });
                    let (at, of) = match ended {
                        Ended::Done { of } => (of, of),
                        Ended::Paused { at, of } => (at, of),
                    };
                    status = standing(&words, names, Some((found, at, of)));
                    if at < of {
                        more = Some((address(SEARCH_PAGE, &typed, &format!("&inside=1&from={at}")), "Keep searching"));
                    }
                    nothing = rows.is_empty() && at == of;
                }
                _ if reads => {
                    status = match names {
                        Some(_) => format!("{} Looking inside documents, and adding what turns up below.", status),
                        None => "Looking inside documents, and adding what turns up below.".to_owned(),
                    };
                    stream = Some(address(INSIDE, &typed, ""));
                    more = Some((address(SEARCH_PAGE, &typed, "&inside=1"), "Search inside documents"));
                }
                _ => {
                    // Filters alone list what passes them.
                    if query.named().is_empty() && !query.is_empty() {
                        status = format!("{}.", count(named, "match", "matches"));
                    }
                    nothing = rows.is_empty() && !query.is_empty();
                }
            }
            let results = Results {
                words: if words.is_empty() { query.named().join(" ") } else { words },
                rows,
                names: named,
                status,
                unread: query.unread().to_vec(),
                stream,
                more,
                nothing,
            };
            let mut page = page(&app, Some(&who), At::Nowhere, Body::Found(Box::new(results)));
            page.sought = typed;
            Ok(page)
        }
    });
    match shown.await {
        Ok(page) => {
            let title = if typed.is_empty() { "Search".to_owned() } else { format!("{typed} · Search") };
            send(StatusCode::OK, &title, page, None).await
        }
        Err(refusal) => refused(&app, Some(&who), &refusal).await,
    }
}

/// A piece of a page, drawn by itself for a script to put in place. The ids yewi gave what is in it are
/// set apart from the page's own, which count from one as these do.
fn piece(shown: Shown, nth: usize) -> String {
    let drawn = ServerRenderer::<Piece>::with_props(move || PieceProps { shown: Rc::new(shown) }).hydratable(false);
    let html = tokio::runtime::Handle::current().block_on(drawn.render());
    // The page has yewi's script already.
    let html = html.rfind("<script").map_or(html.as_str(), |script| &html[..script]);
    let mut out = String::with_capacity(html.len() + 64);
    let mut parts = html.split("=\"yi-");
    out.push_str(parts.next().unwrap_or_default());
    for part in parts {
        // A class is yewi's own name for a look, and is the same everywhere.
        let named = out.rsplit(' ').next() == Some("class");
        out.push_str(if named { "=\"yi-" } else { "=\"yi-found-" });
        if !named {
            out.push_str(&format!("{nth}-"));
        }
        out.push_str(part);
    }
    out
}

/// Looks inside documents for what was typed and writes what it finds, a line of JSON for each thing a
/// script shows: how far the look is, a row, a mark on a row the page already has, and how it ended.
pub async fn inside(State(app): State<Shared>, Visitor(who): Visitor, Query(asked): Query<Sought>) -> Response {
    let turn = app.searches.turn(&who.person.id).await;
    let (lines, read) = mpsc::channel::<Result<String, std::convert::Infallible>>(64);
    tokio::task::spawn_blocking(move || {
        let said = |line: serde_json::Value| lines.blocking_send(Ok(format!("{line}\n"))).is_ok();
        let stop: &AtomicBool = &turn.stop;
        let (all, now) = (app.everything(&who), app.now());
        let (query, rows, keys) = by_name(asked.q.trim(), &all, now);
        let (words, names) = (query.said().join(" "), query.names().then_some(rows.len()));
        let mut found = 0;
        let ended = app.look(&who, &query, &all, asked.from, (A_WHILE, stop), |told| match told {
            Told::Started { of, from } => said(json!({ "of": of, "looked": from })),
            Told::Looked(looked) => said(json!({ "looked": looked })),
            Told::Found(reached, passage, looked) => {
                let key = reached.key();
                if keys.contains(&key) {
                    let tag = piece(Shown::Mentions(passage.mentions), looked);
                    return said(json!({ "also": key, "tag": tag, "looked": looked }));
                }
                found += 1;
                let hit = Hit { key, find: words.clone(), passage: Some(passage), ..Hit::default() };
                let row = piece(Shown::Row(Box::new(self::found(&reached, hit, now))), looked);
                said(json!({ "row": row, "looked": looked }))
            }
        });
        let (at, of, how) = match ended {
            Ended::Done { of } => (of, of, "done"),
            Ended::Paused { at, of } => (at, of, "paused"),
        };
        // A look that goes on from an earlier one is told what that one found.
        let (whole, found) = (at == of, asked.found + found);
        let none = (whole && found == 0 && names.unwrap_or(0) == 0).then(|| piece(Shown::Nothing(words.clone()), 0));
        let standing = whole.then(|| standing(&words, names, Some((found, at, of))));
        said(json!({ "end": how, "looked": at, "of": of, "said": standing, "none": none }));
    });
    let headers = [
        (CONTENT_TYPE, "application/x-ndjson; charset=utf-8"),
        (CACHE_CONTROL, "no-store"),
        (X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ];
    (headers, Sent::from_stream(ReceiverStream::new(read))).into_response()
}

#[derive(Deserialize)]
pub struct Offered {
    key: String,
    #[serde(default)]
    q: String,
}

/// What the box puts in place of the word being typed, and what it says beside it.
#[derive(Serialize)]
pub struct Offer {
    value: String,
    says: String,
}

/// The values a filter can have that start as `q` does, of what the person can open.
pub async fn suggest(
    State(app): State<Shared>,
    Visitor(who): Visitor,
    Query(asked): Query<Offered>,
) -> Answer<Json<Vec<Offer>>> {
    blocking(move || {
        let spaces: Vec<(String, String)> =
            app.spaces(&who).into_iter().map(|(space, _)| (space.id(), space.name.clone())).collect();
        let offered = offers(&asked.key, &asked.q, &app.everything(&who), &spaces);
        Ok(Json(offered.into_iter().map(|(value, says)| Offer { value, says }).collect()))
    })
    .await
}

/// The filter that keeps a search to the folder at `path` of the space called `space`.
pub fn within(space: &str, path: &str) -> String {
    let place = if path.is_empty() { space.to_owned() } else { format!("{space}/{path}") };
    if place.contains(char::is_whitespace) { format!("in:\"{place}\"") } else { format!("in:{place}") }
}
