//! The user's document library: indexing, searching and reading it.

use super::User;
use crate::{
    agent::images::Describer,
    documents::{Kind, pdf_page, pdf_part},
    memory::memories::{
        embeddings::{Embedder, Side},
        routed_embedding::as_input,
    },
    store::{DocumentRow, FoundPage, NewDocument},
};
use anyhow::{Context, Result, anyhow};
use futures::{StreamExt, stream};
use std::sync::Arc;
use uuid::Uuid;

/// Pages embedded at once, so a long document does not flood the provider.
const AT_ONCE: usize = 4;

/// A document just indexed.
pub(crate) struct Indexed {
    pub(crate) id: String,
    pub(crate) pages: usize,
    /// Pages not embedded: a scan nothing could read, or a call that failed.
    /// Searches try them again.
    pub(crate) unread: usize,
}

impl User {
    /// Keeps `data` as the document `name` and embeds its pages.
    pub(crate) async fn index_document(
        &self,
        name: &str,
        data: Vec<u8>,
        reader: Option<&Describer>,
    ) -> Result<Indexed> {
        let embedder = self.embedder().await?;
        let (kind, pages, data) = tokio::task::spawn_blocking(move || {
            let kind = Kind::of(&data)?;
            let pages = kind.pages(&data)?;
            anyhow::Ok((kind, pages, data))
        })
        .await
        .context("reading the document failed")??;
        let new = NewDocument {
            name,
            mime: kind.into(),
            data: &data,
            pages: &pages,
        };
        let id = self.store.add_document(&self.key, new).await?;
        let unread = self.embed_documents(&embedder, reader).await?;

        Ok(Indexed {
            id,
            pages: pages.len(),
            unread,
        })
    }

    /// The pages closest to `query`, in one document or all.
    pub(crate) async fn search_documents(
        &self,
        query: &str,
        document: Option<&str>,
        limit: i64,
        reader: Option<&Describer>,
    ) -> Result<Vec<FoundPage>> {
        let embedder = self.embedder().await?;
        // After a change of model, or a call that failed part way.
        self.embed_documents(&embedder, reader).await?;

        let style = embedder.model.style;
        let text = style.query(query);
        let vector = self
            .store
            .embedding_for(
                &self.key,
                as_input(style.input_type(Side::Query), async {
                    Ok(embedder.provider.embed(&text).await?)
                }),
            )
            .await?;
        self.store
            .closest_pages(&self.key, embedder.model.id, vector, document, limit)
            .await
    }

    /// The bytes of the file `name` the user attached to an earlier message of `chat`.
    pub(crate) async fn attached_data(&self, chat: Uuid, name: &str) -> Result<Option<Vec<u8>>> {
        let Some((id, size)) = self.store.attached_file(&self.key, chat, name).await? else {
            return Ok(None);
        };
        let part = self.file_part(&id, 0, u64::try_from(size)?).await?;
        Ok(part.map(|part| part.data))
    }

    pub(crate) async fn documents(&self) -> Result<Vec<DocumentRow>> {
        self.store.documents(&self.key).await
    }

    pub(crate) async fn document_page(&self, id: &str, page: i32) -> Result<Option<FoundPage>> {
        self.store.document_page(&self.key, id, page).await
    }

    /// Page `page` of the PDF document `id` as a file of its own.
    pub(crate) async fn document_pdf_page(&self, id: &str, page: i32) -> Result<Vec<u8>> {
        let data = self
            .store
            .document_data(&self.key, id)
            .await?
            .context("no such document")?;
        split(Arc::new(data), page).await
    }

    pub(crate) async fn forget_document(&self, id: &str) -> Result<bool> {
        self.store.forget_document(&self.key, id).await
    }

    async fn embedder(&self) -> Result<Embedder> {
        self.store.embedder(&self.key).await?.ok_or_else(|| {
            anyhow!("No embedding model is set up, so documents cannot be indexed or searched.")
        })
    }

    /// Embeds every page that has no vector of `embedder`'s model yet, and
    /// returns how many could not be.
    async fn embed_documents(
        &self,
        embedder: &Embedder,
        reader: Option<&Describer>,
    ) -> Result<usize> {
        let waiting = self
            .store
            .unembedded_pages(&self.key, embedder.model.id)
            .await?;
        let mut unread = 0;

        for of_one in waiting.chunk_by(|a, b| a.document == b.document) {
            let data = match of_one[0].mime == <&str>::from(Kind::Pdf) {
                true => self
                    .store
                    .document_data(&self.key, &of_one[0].document)
                    .await?
                    .map(Arc::new),
                false => None,
            };
            let jobs: Vec<_> = of_one
                .iter()
                .map(|page| self.embed_page(embedder, reader, data.clone(), page))
                .collect();
            let done: Vec<Result<bool>> =
                stream::iter(jobs).buffer_unordered(AT_ONCE).collect().await;

            // One bad page must not keep the rest, or a search, from working.
            for done in done {
                match done {
                    Ok(true) => {}
                    Ok(false) => unread += 1,
                    Err(error) => {
                        log::warn!("unable to embed a document page: {error:#}");
                        unread += 1;
                    }
                }
            }
        }

        Ok(unread)
    }

    /// Embeds one page: the PDF itself where the model reads it, else its
    /// text, read off the page first when it is a scan. `false` when neither.
    async fn embed_page(
        &self,
        embedder: &Embedder,
        reader: Option<&Describer>,
        pdf: Option<Arc<Vec<u8>>>,
        page: &FoundPage,
    ) -> Result<bool> {
        let style = embedder.model.style;
        let mut text = page.text.clone();
        let vector = match (&embedder.pages, pdf) {
            (Some(pages), Some(pdf)) => {
                let pdf = split(pdf, page.page).await?;
                self.store
                    .embedding_for(&self.key, async { Ok(pages.embed_page(&pdf).await?) })
                    .await?
            }
            (_, pdf) => {
                if text.is_empty() {
                    let (Some(reader), Some(pdf)) = (reader, pdf) else {
                        return Ok(false);
                    };
                    let part = pdf_part(&page.name, split(pdf, page.page).await?);
                    text = reader.transcribe(&part).await?;
                }

                let input = style.document(&page.name, &text);
                self.store
                    .embedding_for(
                        &self.key,
                        as_input(style.input_type(Side::Document), async {
                            Ok(embedder.provider.embed(&input).await?)
                        }),
                    )
                    .await?
            }
        };
        let page = FoundPage {
            document: page.document.clone(),
            name: page.name.clone(),
            mime: page.mime.clone(),
            page: page.page,
            text,
        };

        self.store
            .put_page_vector(&page, embedder.model.id, vector)
            .await?;
        Ok(true)
    }
}

async fn split(data: Arc<Vec<u8>>, page: i32) -> Result<Vec<u8>> {
    let page = u32::try_from(page).context("no such page")?;
    tokio::task::spawn_blocking(move || pdf_page(&data, page))
        .await
        .context("splitting the PDF failed")?
}
