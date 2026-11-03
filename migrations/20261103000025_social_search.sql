-- Full-text documents for content, written with tags and mentions by
-- `una_social::index_text`, and trigram indexes for finding profiles.

CREATE EXTENSION IF NOT EXISTS pg_trgm;

CREATE TABLE content_search (
    content_id bigint PRIMARY KEY REFERENCES content (id) ON DELETE CASCADE,
    document   tsvector NOT NULL
);
CREATE INDEX content_search_document ON content_search USING gin (document);

CREATE INDEX profiles_display_name_trgm ON profiles USING gin (display_name gin_trgm_ops);
CREATE INDEX profiles_handle_trgm ON profiles USING gin ((handle::text) gin_trgm_ops);
