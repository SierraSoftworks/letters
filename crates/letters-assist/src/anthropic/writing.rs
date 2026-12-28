//! Claude writing a passage of the document, with drawings of its own and charts that Anthropic's code
//! execution tool plots.
//!
//! What that tool saves is a file on Anthropic's side. The ones the passage shows are fetched, and all of them
//! are deleted there, however the work ended.

use std::time::Duration;

use anthropic::CallError;
use anthropic::types::beta::messages::{
    BetaBashCodeExecutionToolResultBlockContent as Shell, BetaCodeExecutionTool20260521,
    BetaCodeExecutionToolResultBlockContent as Code, BetaContentBlock, BetaMessage,
};

use super::{Claude, Line, with_tools};
use crate::brief::{self, By, Tools};
use crate::desk::Desk;
use crate::studio::Studio;
use crate::work::{self, Refused};
use crate::{Picture, Piece, Prompt, Trouble};

/// The longest one request may take: what it has plotted is plotted while it waits.
const PATIENCE: Duration = Duration::from_secs(300);
/// The largest chart that is fetched, in bytes.
const LARGEST: i64 = 3 << 20;

impl Claude {
    /// Has the model write the passage, and leaves nothing of it at Anthropic.
    pub(super) async fn piece(
        &self,
        model: &str,
        prompt: &Prompt,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Piece, Refused> {
        let mut saved = Vec::new();
        let mut written = self.write_with(model, prompt, stopped, true, &mut saved).await;
        // The key's organisation may have switched code execution off. Everything but a chart does without it.
        if written.as_ref().is_err_and(|refused| refused.model) {
            written = self.write_with(model, prompt, stopped, false, &mut saved).await;
        }
        for file in saved {
            // One that is not deleted now is not worth the passage.
            let _ = self.client.files().delete(file.as_str()).await;
        }
        written
    }

    /// The same, with the files that were saved on the way noted in `saved`.
    async fn write_with(
        &self,
        model: &str,
        prompt: &Prompt,
        stopped: &dyn Fn() -> bool,
        charts: bool,
        saved: &mut Vec<String>,
    ) -> Result<Piece, Refused> {
        let tools = Tools { draws: true, paints: false };
        let mut role = brief::writes(tools);
        if charts {
            role = format!("{role}\n\n{}", brief::CHARTS);
        }
        let mut asks = with_tools(model, role, vec![(By::Author, brief::prompt(prompt))], Studio::tools(tools));
        if charts {
            asks = asks.add_tool(BetaCodeExecutionTool20260521::new());
        }
        let studio = Studio::new(Desk::new(&prompt.passages), &*self.lend);
        let mut line = Line::new(self, asks, PATIENCE);
        let piece = work::piece(&mut line, studio, stopped).await;
        saved.append(&mut line.saved);
        piece
    }

    /// The charts of these names among the files `saved`, the last of a name being the one that counts, or in
    /// words for the model why one cannot be used.
    pub(super) async fn charts(
        &self,
        names: &[&str],
        saved: &[String],
    ) -> Result<Result<Vec<Picture>, String>, Refused> {
        let (mut charts, mut there) = (Vec::new(), Vec::new());
        for file in saved.iter().rev() {
            let file = self.client.files().retrieve_metadata(file.as_str()).await.map_err(lost)?;
            let name = file.filename.rsplit('/').next().unwrap_or_default().to_owned();
            if there.contains(&name) {
                continue;
            }
            if names.contains(&name.as_str()) {
                if !matches!(file.mime_type.as_str(), "image/png" | "image/jpeg") || file.size_bytes > LARGEST {
                    return Ok(Err(format!("{name} is not a PNG of less than 3 MB. Save it as one.")));
                }
                let bytes = self.client.files().download(file.id.as_str()).await.map_err(lost)?.bytes().await;
                let bytes = bytes.map_err(|_| Refused::from(Trouble::Unreachable))?.to_vec();
                charts.push(Picture { name: name.clone(), bytes, scale: 1.0 });
            }
            there.push(name);
        }
        Ok(Ok(charts))
    }
}

/// A file that could not be fetched says nothing of the model.
fn lost(error: CallError) -> Refused {
    Refused::from(error).why.into()
}

/// The files that code saved in this answer.
pub(super) fn files(said: &BetaMessage) -> Vec<String> {
    let mut files = Vec::new();
    for block in &said.content {
        match block {
            BetaContentBlock::BashCodeExecutionToolResult(ran) => {
                if let Shell::Result(ran) = &ran.content {
                    files.extend(ran.content.iter().map(|file| file.file_id.clone()));
                }
            }
            BetaContentBlock::CodeExecutionToolResult(ran) => match &ran.content {
                Code::Result(ran) => files.extend(ran.content.iter().map(|file| file.file_id.clone())),
                Code::EncryptedCodeExecutionResult(ran) => {
                    files.extend(ran.content.iter().map(|file| file.file_id.clone()));
                }
                _ => {}
            },
            _ => {}
        }
    }
    files
}
