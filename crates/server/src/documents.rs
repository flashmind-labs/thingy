//! Splitting a file into the pages the library indexes: a PDF's own pages,
//! or pieces of a text.

use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use flashmind::types::ContentPart;
use std::panic::catch_unwind;
use text_splitter::TextSplitter;

/// The most characters in a piece of a text, about a printed page and well
/// inside every model's input.
const PIECE: usize = 4000;

/// What kind of file a document is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::IntoStaticStr)]
pub(crate) enum Kind {
    #[strum(serialize = "application/pdf")]
    Pdf,
    #[strum(serialize = "text/plain")]
    Text,
}

impl Kind {
    pub(crate) fn of(data: &[u8]) -> Result<Self> {
        if data.starts_with(b"%PDF") {
            return Ok(Self::Pdf);
        }

        if std::str::from_utf8(data).is_ok_and(|text| !text.contains('\0')) {
            return Ok(Self::Text);
        }

        bail!("Only PDFs and text can be indexed: turn the file into one of them first.")
    }

    /// The text of each page, empty for a page that is only a picture.
    pub(crate) fn pages(self, data: &[u8]) -> Result<Vec<String>> {
        let pages: Vec<String> = match self {
            Self::Pdf => {
                let count = load(data)?.get_pages().len();
                // A PDF whose text cannot be read still has its pages.
                // The extractor panics on some files it cannot parse.
                let mut texts = catch_unwind(|| pdf_extract::extract_text_from_mem_by_pages(data))
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default();
                texts.resize(count, String::new());
                texts.iter().map(|text| text.trim().to_owned()).collect()
            }
            Self::Text => TextSplitter::new(PIECE)
                .chunks(std::str::from_utf8(data).context("the text is not UTF-8")?)
                .map(str::to_owned)
                .collect(),
        };

        if pages.is_empty() {
            bail!("There is nothing in it to index.");
        }

        Ok(pages)
    }
}

/// Page `page` of the PDF `data`, counted from 1, as a PDF of its own.
pub(crate) fn pdf_page(data: &[u8], page: u32) -> Result<Vec<u8>> {
    let mut document = load(data)?;
    let pages = document.get_pages();

    if !pages.contains_key(&page) {
        bail!("The PDF has no page {page}.");
    }

    let others: Vec<u32> = pages.into_keys().filter(|&other| other != page).collect();
    document.delete_pages(&others);
    document.prune_objects();

    let mut out = Vec::new();
    document
        .save_to(&mut out)
        .context("could not write the page")?;
    Ok(out)
}

/// A one-page PDF as a chat model takes it.
pub(crate) fn pdf_part(name: &str, data: Vec<u8>) -> ContentPart {
    ContentPart::Document {
        media_type: <&str>::from(Kind::Pdf).to_owned(),
        filename: name.to_owned(),
        data: STANDARD.encode(data),
    }
}

fn load(data: &[u8]) -> Result<lopdf::Document> {
    lopdf::Document::load_mem(data).context("the PDF cannot be read; it may be locked or damaged")
}

#[cfg(test)]
#[path = "tests/documents.rs"]
pub(crate) mod tests;
