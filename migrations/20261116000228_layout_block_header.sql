-- Blocks get UNA's header: a line under the title (its own words, or a
-- catalog key) and two icons, the small one before the title ("Title
-- icon") and a larger one in a tile before the title and the line
-- ("Header icon"). `page_blocks` holds a few rows per page.

ALTER TABLE page_blocks
    ADD COLUMN description text NOT NULL DEFAULT '' CHECK (char_length(description) <= 300),
    ADD COLUMN description_key text CHECK (description_key ~ '^[a-z0-9_.]{1,100}$'),
    ADD COLUMN icon text CHECK (icon ~ '^[a-z0-9-]{1,40}$'),
    ADD COLUMN header_icon text CHECK (header_icon ~ '^[a-z0-9-]{1,40}$');

-- The sign-in and sign-up blocks as UNA's: a title icon and a line under
-- the title, where the site set neither.
UPDATE page_blocks SET icon = 'user-round-key', description_key = 'block.sign_in.description'
WHERE kind = 'layout.form' AND params->>'name' = 'identity.login'
    AND icon IS NULL AND header_icon IS NULL AND description = '' AND description_key IS NULL;

UPDATE page_blocks SET icon = 'user-plus', description_key = 'block.sign_up.description'
WHERE kind = 'layout.form' AND params->>'name' = 'identity.register'
    AND icon IS NULL AND header_icon IS NULL AND description = '' AND description_key IS NULL;
