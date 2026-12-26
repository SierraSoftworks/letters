//! Search in the server's pages: what names answer with the page, what documents say after it, and that
//! nobody finds what they cannot open.

mod common;

use axum::http::StatusCode;
use common::{Browser, Server, URL};
use letters_api::paths;
use letters_server::pages::{ACT_IMPORT, ACT_NEW_FOLDER, FIND, INSIDE, SEARCH_PAGE, SUGGEST};
use serde_json::Value;

/// A family's papers: a folder of the house in the family's space, and a note of Ben's own.
async fn papers(name: &str) -> (Server, Browser) {
    let server = Server::new(name);
    let mut ben = server.reader("ben", &["family"]);
    ben.fill(ACT_NEW_FOLDER, &[("space", "family"), ("folder", ""), ("name", "House")]).await;
    let files = [
        ("family", "House", "Boiler service notes.md", "# March visit\n\nThe engineer replaced the thermostat."),
        ("family", "House", "Kitchen renovation plan.md", "# Electrics\n\nThe heating needs its own thérmostat."),
        ("family", "", "Budget.md", "Budget: boiler service 95 in March."),
        ("home", "", "Reading list.md", "Piranesi, and a book about a boiler."),
    ];
    for (space, folder, file, text) in files {
        let made = ben.hand(ACT_IMPORT, &[("space", space), ("folder", folder)], (file, text.as_bytes()), URL).await;
        assert!(made.location().starts_with("/d/"), "{file}: {}", made.location());
    }
    (server, ben)
}

fn search(typed: &str) -> String {
    format!("{SEARCH_PAGE}?{FIND}={}", paths::segment(typed))
}

async fn page(browser: &mut Browser, path: &str) -> String {
    let raw = browser.get(path).await;
    assert_eq!(raw.status, StatusCode::OK, "{path}: {}", raw.text());
    raw.text()
}

/// The names of the rows a page of results lists, in their order.
fn rows(page: &str) -> Vec<String> {
    let names = page.split("class=\"lt-file__name\"").skip(1);
    let text = |row: &str| {
        let name = row.split_once('>').map_or("", |(_, rest)| rest);
        let name = name.replace("<mark class=\"lt-hit\">", "").replace("</mark>", "");
        name.split('<').next().unwrap_or_default().to_owned()
    };
    names.map(text).collect()
}

/// What a look inside documents wrote, line by line.
async fn inside(browser: &mut Browser, typed: &str, more: &str) -> Vec<Value> {
    let raw = browser.get(&format!("{INSIDE}?{FIND}={}{more}", paths::segment(typed))).await;
    assert_eq!(raw.status, StatusCode::OK, "{typed}");
    raw.text().lines().map(|line| serde_json::from_str(line).expect("each line is JSON")).collect()
}

/// The rows among `lines`, as the names they show.
fn found(lines: &[Value]) -> Vec<String> {
    lines.iter().filter_map(|line| line["row"].as_str()).flat_map(rows).collect()
}

#[tokio::test]
async fn names_answer_with_the_page_from_everywhere_the_person_reaches() {
    let (_server, mut ben) = papers("search-names").await;
    let cases = [
        ("boil", vec!["Boiler service notes"]),
        ("kit pl", vec!["Kitchen renovation plan"]),
        ("reading", vec!["Reading list"]),
        // Filters narrow, and alone they list what passes them.
        ("in:House", vec!["Boiler service notes", "Kitchen renovation plan"]),
        ("in:family/house boil", vec!["Boiler service notes"]),
        ("in:Home", vec!["Reading list"]),
        ("is:folder", vec!["House"]),
        ("name:budget", vec!["Budget"]),
        ("xylophone", vec![]),
    ];
    for (typed, wanted) in cases {
        let mut got = rows(&page(&mut ben, &search(typed)).await);
        got.sort();
        assert_eq!(got, wanted, "{typed}");
    }
    // A folder is found as a document is, before what is found by being in it.
    assert_eq!(rows(&page(&mut ben, &search("house")).await).first().map(String::as_str), Some("House"));
    let shown = page(&mut ben, &search("boil")).await;
    assert!(shown.contains("<mark class=\"lt-hit\">Boil</mark>"), "the letters that answered are marked");
    assert!(shown.contains("Family / House"), "a row says where it is");
    assert!(shown.contains("value=\"boil\""), "the box keeps what was typed");
    assert!(shown.contains(&format!("data-inside=\"{INSIDE}?{FIND}=boil\"")), "the page says where the rest is read");
    // Nothing to read documents for: the page says so and asks for no look.
    for typed in ["name:budget", "is:folder", ""] {
        assert!(!page(&mut ben, &search(typed)).await.contains("data-inside"), "{typed}");
    }
}

#[tokio::test]
async fn what_documents_say_is_found_after_the_page() {
    let (_server, mut ben) = papers("search-inside").await;
    // No name holds the word: two documents say it, one with an accent, and each row shows the passage.
    let lines = inside(&mut ben, "thermostat", "").await;
    let mut names = found(&lines);
    names.sort();
    assert_eq!(names, ["Boiler service notes", "Kitchen renovation plan"]);
    let row = lines.iter().filter_map(|line| line["row"].as_str()).find(|row| row.contains("Boiler")).unwrap();
    assert!(row.contains("<mark class=\"lt-hit\">thermostat</mark>"), "the word is marked in its passage: {row}");
    assert!(row.contains("March visit"), "the passage says the heading it is under");
    assert!(row.contains(&format!("?{FIND}=thermostat\"")), "the row opens the document at the word");
    let row = lines.iter().filter_map(|line| line["row"].as_str()).find(|row| row.contains("Kitchen")).unwrap();
    assert!(row.contains(&format!("?{FIND}=th%C3%A9rmostat\"")), "the word goes as the document writes it: {row}");
    let end = lines.last().unwrap();
    assert_eq!((end["end"].as_str(), end["looked"].as_u64(), end["of"].as_u64()), (Some("done"), Some(4), Some(4)));
    assert!(end["said"].as_str().unwrap().contains("2 documents mention"), "{end}");

    // A row the page has by its name is marked, and is no second row.
    let lines = inside(&mut ben, "boiler", "").await;
    let mut names = found(&lines);
    names.sort();
    assert_eq!(names, ["Budget", "Reading list"]);
    let lines = inside(&mut ben, "budget", "").await;
    assert!(found(&lines).is_empty(), "the page has the row already");
    let also = lines.iter().find(|line| line["also"] == "family/Budget.let").expect("the row is marked");
    assert!(also["tag"].as_str().unwrap().contains("1 mention inside"), "{also}");
    let row = lines.iter().find_map(|line| line["row"].as_str());
    assert!(row.is_none_or(|row| !row.contains("<script")), "a row brings no script");

    // Filters are settled before a file is read, and a word kept to the text asks nothing of names.
    let cases =
        [("boiler in:Home", 1, vec!["Reading list"]), ("text:heating in:House", 2, vec!["Kitchen renovation plan"])];
    for (typed, read, wanted) in cases {
        let lines = inside(&mut ben, typed, "").await;
        assert_eq!(found(&lines), wanted, "{typed}");
        assert_eq!(lines.last().unwrap()["of"].as_u64(), Some(read), "{typed}");
    }
    assert!(rows(&page(&mut ben, &search("text:boiler")).await).is_empty(), "no name is asked");

    // Words found nowhere end with what to show in place of rows.
    let end = inside(&mut ben, "xylophone", "").await.pop().unwrap();
    assert!(end["none"].as_str().is_some_and(|none| none.contains("Nothing matches")), "{end}");
    // A look that goes on from where another stopped reads the rest alone. It goes on just before the last
    // document that says the word, whichever that is: their order hangs on the second each was written in.
    let lines = inside(&mut ben, "boiler", "").await;
    let last = lines.iter().filter(|line| !line["row"].is_null() || !line["also"].is_null()).next_back().unwrap();
    let from = last["looked"].as_u64().unwrap() - 1;
    let rest = inside(&mut ben, "boiler", &format!("&from={from}&found=1")).await;
    assert_eq!(rest.first().unwrap()["looked"].as_u64(), Some(from));
    let said = rest.last().unwrap()["said"].as_str().unwrap_or_default().to_owned();
    assert!(said.contains("2 more documents mention"), "what the earlier look found is counted: {said}");
    let told = rest.iter().find(|line| !line["row"].is_null() || !line["also"].is_null()).unwrap();
    assert_eq!(told["looked"].as_u64(), Some(from + 1), "what is found says how far the look is: {told}");
    assert_eq!(found(&rest).len() + rest.iter().filter(|line| !line["also"].is_null()).count(), 1, "{rest:?}");
}

#[tokio::test]
async fn a_browser_with_no_script_is_sent_the_page_with_the_look_made() {
    let (server, mut ben) = papers("search-plain").await;
    // A file that is no document yet is read as well.
    std::fs::write(server.scratch.0.join("family").join("Quotes.md"), "A smart thermostat is included.").unwrap();
    let first = page(&mut ben, &search("thermostat")).await;
    let link = format!("{}&amp;inside=1", search("thermostat"));
    assert!(first.contains(&link), "the page offers the look to a browser that runs no script");
    let whole = page(&mut ben, &format!("{}&inside=1", search("thermostat"))).await;
    let mut names = rows(&whole);
    names.sort();
    assert_eq!(names, ["Boiler service notes", "Kitchen renovation plan", "Quotes.md"]);
    assert!(whole.contains("3 documents mention") && !whole.contains("data-inside"), "the page says how it ended");
}

#[tokio::test]
async fn nobody_finds_what_they_cannot_open() {
    let (server, mut ben) = papers("search-reach").await;
    // A friend reads the family's space, and not Ben's own.
    let mut guest = server.reader("guest", &["friends"]);
    assert_eq!(rows(&page(&mut guest, &search("boil")).await), ["Boiler service notes"]);
    assert!(rows(&page(&mut guest, &search("reading")).await).is_empty());
    assert_eq!(found(&inside(&mut guest, "boiler", "").await), ["Budget"]);
    // Someone with no space but their own finds none of it, by name, by text or among what the box offers.
    let mut other = server.reader("other", &[]);
    for typed in ["boil", "house", "in:House"] {
        assert!(rows(&page(&mut other, &search(typed)).await).is_empty(), "{typed}");
    }
    assert!(found(&inside(&mut other, "boiler", "").await).is_empty());
    let offered = |raw: common::Raw| {
        raw.json::<Vec<Value>>().into_iter().map(|offer| offer["value"].to_string()).collect::<Vec<_>>()
    };
    let places = format!("{SUGGEST}?key=in&q=");
    assert!(offered(ben.get(&places).await).contains(&"\"Family/House\"".to_owned()));
    assert_eq!(offered(other.get(&places).await), ["\"Home\""]);
    let people = format!("{SUGGEST}?key=author&q=b");
    assert_eq!(offered(ben.get(&people).await), ["\"Ben\""]);
    assert!(offered(other.get(&people).await).is_empty());
    // And a browser with no session is sent to sign in.
    let mut visitor = server.visitor();
    for path in [search("boil"), format!("{INSIDE}?{FIND}=boil"), places] {
        let raw = visitor.get(&path).await;
        assert!(raw.status.is_redirection() && !raw.text().contains("Boiler"), "{path}");
    }
}

#[tokio::test]
async fn every_page_has_the_box_and_a_folder_offers_itself() {
    let (_server, mut ben) = papers("search-box").await;
    let house = page(&mut ben, &paths::folder_page("family", "House")).await;
    assert!(house.contains(&format!("action=\"{SEARCH_PAGE}\"")) && house.contains(&format!("name=\"{FIND}\"")));
    assert!(house.contains("data-within=\"in:Family/House\""), "the box can keep a search to this folder");
    let raw = ben.get(&paths::folder_page("family", "")).await;
    assert!(raw.header("content-security-policy").contains("connect-src 'self'"), "the script may ask this server");
    // What names a filter and cannot be one is said, and looked for as a word.
    let odd = page(&mut ben, &search("after:soon")).await;
    assert!(odd.contains("after:soon") && odd.contains("a value the filter cannot have"), "the page says so");
}
