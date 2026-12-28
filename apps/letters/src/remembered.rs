//! What is remembered of single documents on this device, one thing in each file of `~/.letters`.
//!
//! It is kept outside the documents: a document is everyone's, and this is one person's.

use std::path::{Path, PathBuf};
use std::{fs, io};

use serde_json::{Value, json};

/// How many documents are remembered.
const REMEMBERED: usize = 500;

/// A list by a document's id. The file is read at each question and rewritten at each change, since every
/// window of every running copy of the app shares it.
#[derive(Clone, Debug)]
pub struct Remembered {
    file: PathBuf,
    /// What the file calls the thing it remembers.
    what: &'static str,
}

impl Remembered {
    /// What the user whose home folder is `home` has in the file of this `name`.
    pub fn of(home: &Path, name: &str, what: &'static str) -> Self {
        Self::at(home.join(".letters").join(name), what)
    }

    pub fn at(file: impl Into<PathBuf>, what: &'static str) -> Self {
        Self { file: file.into(), what }
    }

    /// The documents and what is remembered of each, the latest first. A list that cannot be read is an
    /// empty one.
    fn listed(&self) -> Vec<(String, Value)> {
        let entry = |entry: &Value| Some((entry["document"].as_str()?.to_owned(), entry.get(self.what)?.clone()));
        let read = fs::read(&self.file).ok().and_then(|json| serde_json::from_slice::<Value>(&json).ok());
        read.as_ref().and_then(Value::as_array).map(|list| list.iter().filter_map(entry).collect()).unwrap_or_default()
    }

    pub fn of_document(&self, id: &str) -> Option<Value> {
        self.listed().into_iter().find(|(document, _)| document == id).map(|(_, value)| value)
    }

    /// Remembers `value` of the document of this `id`, in place of what was remembered before.
    pub fn remember(&self, id: &str, value: Value) -> io::Result<()> {
        let mut listed = self.listed();
        listed.retain(|(document, _)| document != id);
        listed.insert(0, (id.to_owned(), value));
        listed.truncate(REMEMBERED);
        let entry = |(document, value): &(String, Value)| json!({ "document": document, self.what: value });
        let list: Value = listed.iter().map(entry).collect();
        // Written beside and renamed, so that a crash leaves a whole list or the last one.
        let beside = self.file.with_extension("json.new");
        fs::create_dir_all(self.file.parent().unwrap_or(Path::new("")))?;
        fs::write(&beside, format!("{list:#}\n"))?;
        fs::rename(&beside, &self.file)
    }
}
