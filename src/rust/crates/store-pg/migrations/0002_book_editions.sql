-- 1.1.0: book editions (issue #20, docs/design/book-editions.md section 6, DEC-871).
-- Additive: two new tables and one nullable column. Existing entries keep no edition and
-- read the page total of their work, as before.

-- An edition (manifestation) of a book: shared by every reader of that copy, linked to the
-- work item. Stored when somebody picks it (or an ISBN search answers it).
CREATE TABLE book_editions (
  id uuid PRIMARY KEY,
  item_id uuid NOT NULL REFERENCES catalog_items(id) ON DELETE CASCADE,
  title text, subtitle text, edition_name text,
  format text NOT NULL DEFAULT 'unknown'
    CHECK (format IN ('hardcover','paperback','ebook','audio','other','unknown')),
  format_text text,
  publishers text[] NOT NULL DEFAULT '{}',
  published text, year int,
  pages int CHECK (pages > 0), pages_from text,
  language text,
  cover_asset text, cover_url text,
  provenance jsonb NOT NULL DEFAULT '{}',
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now()
);

-- The ids of an edition at sources (`openlibrary` OL...M, `isbn` 13 digits): one edition per id.
CREATE TABLE book_edition_ids (
  edition_id uuid NOT NULL REFERENCES book_editions(id) ON DELETE CASCADE,
  source text NOT NULL, value text NOT NULL,
  PRIMARY KEY (source, value)
);

CREATE INDEX book_editions_item ON book_editions(item_id);

-- The edition a person reads; optional, changeable, the work's page total without one.
ALTER TABLE library_entries
  ADD COLUMN edition_id uuid REFERENCES book_editions(id) ON DELETE SET NULL;
