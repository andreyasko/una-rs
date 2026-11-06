-- A block's design per screen, as UNA's Pages builder sets it: the parts of
-- its frame (title, background, padding) and the screens it and each part
-- are hidden on (phone, tablet, desktop, the mobile app). `{}` keeps the
-- frame chosen by the block's kind. Shape: `una_layout::BlockDesign`.
ALTER TABLE page_blocks ADD COLUMN design jsonb NOT NULL DEFAULT '{}'::jsonb;
