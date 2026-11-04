-- Photos, videos and files: one item per uploaded file, as in UNA. The
-- shared row in `content` (kind `photo`, `video` or `file`) carries author,
-- audience, state and counters; this table carries the title, the
-- description and the upload.

CREATE TABLE file_items (
    id             bigint PRIMARY KEY REFERENCES content (id) ON DELETE CASCADE,
    title          text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    -- Sanitized on write; safe to render.
    text_html      text NOT NULL DEFAULT '' CHECK (char_length(text_html) <= 50000),
    text           text NOT NULL DEFAULT '',
    media_id       bigint REFERENCES media (id) ON DELETE SET NULL,
    -- A video on another site instead of an upload; shown as a link preview.
    embed_url      text CHECK (embed_url ~ '^https?://' AND char_length(embed_url) <= 2000),
    -- Set for photos and videos added to an album: they're listed in the
    -- album only, follow its audience and have no activity of their own.
    album_id       bigint,
    album_position integer NOT NULL DEFAULT 0,
    CHECK (media_id IS NOT NULL OR embed_url IS NOT NULL)
);

CREATE INDEX file_items_album ON file_items (album_id, album_position, id) WHERE album_id IS NOT NULL;
CREATE INDEX content_files_recent ON content (kind, published_at DESC, id DESC)
    WHERE kind IN ('photo', 'video', 'file') AND state = 'published';
