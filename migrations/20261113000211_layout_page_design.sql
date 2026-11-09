-- How a page sits on each screen, as UNA's page App config (`padding`, `gap`):
-- the screens its content has no padding around or no gap between blocks.
-- The feed pages run edge to edge on phones, as NEO's home does on UNA.
ALTER TABLE pages ADD COLUMN design jsonb NOT NULL DEFAULT '{}';

UPDATE pages SET design = '{"padding_hidden_on": ["phone"]}'
WHERE uri IN ('/', '/explore') AND design = '{}';
