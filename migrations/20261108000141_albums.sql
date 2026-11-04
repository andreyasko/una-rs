-- Albums: a titled, ordered list of photos and videos. The items are
-- photo and video rows of `file_items` pointing here, so each keeps its
-- own comments, reactions and views, as album media did in UNA.

CREATE TABLE albums (
    id        bigint PRIMARY KEY REFERENCES content (id) ON DELETE CASCADE,
    title     text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    text_html text NOT NULL DEFAULT '' CHECK (char_length(text_html) <= 50000),
    text      text NOT NULL DEFAULT ''
);

ALTER TABLE file_items
    ADD CONSTRAINT file_items_album_fk FOREIGN KEY (album_id) REFERENCES albums (id) ON DELETE CASCADE;

CREATE INDEX content_albums_recent ON content (published_at DESC, id DESC) WHERE kind = 'album' AND state = 'published';
