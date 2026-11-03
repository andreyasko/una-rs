-- Previews of web pages linked from items' text, shared by every item that
-- links the same URL. A job fetches them; items show the ready ones.
CREATE TYPE link_preview_state AS ENUM ('pending', 'ready', 'failed');

CREATE TABLE link_previews (
    id           bigint PRIMARY KEY,
    url          text NOT NULL UNIQUE CHECK (char_length(url) <= 2048),
    state        link_preview_state NOT NULL DEFAULT 'pending',
    title        text NOT NULL DEFAULT '' CHECK (char_length(title) <= 300),
    description  text NOT NULL DEFAULT '' CHECK (char_length(description) <= 1000),
    site_name    text NOT NULL DEFAULT '' CHECK (char_length(site_name) <= 100),
    -- A resized copy of the page's image in media storage.
    image_key    text,
    image_mime   text,
    image_width  integer,
    image_height integer,
    attempts     smallint NOT NULL DEFAULT 0,
    fetched_at   timestamptz,
    created_at   timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX link_previews_stale ON link_previews (fetched_at);

CREATE TABLE content_links (
    content_id bigint NOT NULL REFERENCES content (id) ON DELETE CASCADE,
    link_id    bigint NOT NULL REFERENCES link_previews (id) ON DELETE CASCADE,
    position   smallint NOT NULL,
    -- Removed by the author; kept so editing the text doesn't bring it back.
    hidden     boolean NOT NULL DEFAULT false,
    PRIMARY KEY (content_id, link_id)
);
CREATE INDEX content_links_link ON content_links (link_id);
