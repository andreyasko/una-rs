-- Optional Lucide icon name on discussion categories (e.g. 'megaphone', 'sparkles').
ALTER TABLE discussion_categories
    ADD COLUMN icon text CHECK (icon IS NULL OR icon ~ '^[a-z0-9-]{1,64}$');
