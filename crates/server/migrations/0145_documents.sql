-- What the assistant indexed to search later. Unlike `files`, kept until forgotten.
-- The memory store creates the extension too, but only after the migrations.
CREATE EXTENSION IF NOT EXISTS vector;

CREATE TABLE documents (
    id         TEXT PRIMARY KEY,
    user_id    TEXT NOT NULL REFERENCES users (id) ON UPDATE CASCADE ON DELETE CASCADE,
    name       TEXT NOT NULL,
    mime       TEXT NOT NULL,
    data       BYTEA NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX documents_user ON documents (user_id, created_at);

-- A PDF's pages, or a text's pieces. `text` is empty for a scanned page.
CREATE TABLE document_pages (
    document_id TEXT NOT NULL REFERENCES documents (id) ON DELETE CASCADE,
    page        INTEGER NOT NULL,
    text        TEXT NOT NULL,
    PRIMARY KEY (document_id, page)
);

-- One vector per page and embedding model, so a change of model loses nothing.
-- Untyped `vector`, as `memory_vectors`: every scan is exact.
CREATE TABLE document_vectors (
    document_id TEXT NOT NULL,
    page        INTEGER NOT NULL,
    model       TEXT NOT NULL,
    embedding   vector NOT NULL,
    PRIMARY KEY (document_id, page, model),
    FOREIGN KEY (document_id, page) REFERENCES document_pages (document_id, page) ON DELETE CASCADE
);
