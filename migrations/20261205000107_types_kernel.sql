-- Zero-DDL Runtime Type Kernel: versioned TypeManifest definitions and
-- shared type_items storage over fixed, pre-indexed typed slot columns.
-- Nothing alters tables or creates indexes at runtime.

CREATE TYPE type_manifest_status AS ENUM ('draft', 'published', 'superseded', 'discarded');

CREATE TABLE type_manifests (
    id             bigint PRIMARY KEY,
    type_key       text NOT NULL CHECK (type_key ~ '^[a-z][a-z0-9_]{1,47}$'),
    version        integer NOT NULL DEFAULT 0,
    status         type_manifest_status NOT NULL DEFAULT 'draft',
    label_en       text NOT NULL CHECK (char_length(btrim(label_en)) BETWEEN 1 AND 80),
    label_ru       text NOT NULL CHECK (char_length(btrim(label_ru)) BETWEEN 1 AND 80),
    plural_en      text NOT NULL CHECK (char_length(btrim(plural_en)) BETWEEN 1 AND 80),
    plural_ru      text NOT NULL CHECK (char_length(btrim(plural_ru)) BETWEEN 1 AND 80),
    description_en text NOT NULL DEFAULT '',
    description_ru text NOT NULL DEFAULT '',
    icon           text NOT NULL DEFAULT 'layers',
    fields         jsonb NOT NULL DEFAULT '[]'::jsonb,
    digest         text NOT NULL,
    disabled       boolean NOT NULL DEFAULT false,
    created_by     bigint REFERENCES accounts(id) ON DELETE SET NULL,
    published_by   bigint REFERENCES accounts(id) ON DELETE SET NULL,
    created_at     timestamptz NOT NULL DEFAULT now(),
    updated_at     timestamptz NOT NULL DEFAULT now(),
    published_at   timestamptz
);

CREATE UNIQUE INDEX type_manifests_published_key
    ON type_manifests (type_key) WHERE status = 'published';
CREATE INDEX type_manifests_key_version
    ON type_manifests (type_key, version DESC, id DESC);
CREATE INDEX type_manifests_status_id
    ON type_manifests (status, id DESC);
CREATE INDEX type_manifests_created_by
    ON type_manifests (created_by) WHERE created_by IS NOT NULL;
CREATE INDEX type_manifests_published_by
    ON type_manifests (published_by) WHERE published_by IS NOT NULL;

CREATE TABLE type_items (
    id               bigint PRIMARY KEY REFERENCES content(id) ON DELETE CASCADE,
    type_key         text NOT NULL,
    manifest_version integer NOT NULL,
    title            text NOT NULL CHECK (char_length(btrim(title)) BETWEEN 1 AND 200),
    summary          text NOT NULL DEFAULT '',
    text_slot_1      text,
    text_slot_2      text,
    text_slot_3      text,
    num_slot_1       bigint,
    num_slot_2       bigint,
    time_slot_1      timestamptz,
    ref_slot_1       bigint REFERENCES profiles(id) ON DELETE SET NULL,
    data             jsonb NOT NULL DEFAULT '{}'::jsonb,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX type_items_key_id
    ON type_items (type_key, id DESC);
CREATE INDEX type_items_text1
    ON type_items (type_key, text_slot_1, id DESC) WHERE text_slot_1 IS NOT NULL;
CREATE INDEX type_items_text2
    ON type_items (type_key, text_slot_2, id DESC) WHERE text_slot_2 IS NOT NULL;
CREATE INDEX type_items_text3
    ON type_items (type_key, text_slot_3, id DESC) WHERE text_slot_3 IS NOT NULL;
CREATE INDEX type_items_num1
    ON type_items (type_key, num_slot_1 DESC, id DESC) WHERE num_slot_1 IS NOT NULL;
CREATE INDEX type_items_num2
    ON type_items (type_key, num_slot_2 DESC, id DESC) WHERE num_slot_2 IS NOT NULL;
CREATE INDEX type_items_time1
    ON type_items (type_key, time_slot_1 DESC, id DESC) WHERE time_slot_1 IS NOT NULL;
CREATE INDEX type_items_ref1
    ON type_items (ref_slot_1) WHERE ref_slot_1 IS NOT NULL;

CREATE TRIGGER type_items_card_updated AFTER UPDATE ON type_items
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('content.cards', 'id');
CREATE TRIGGER type_items_card_deleted AFTER DELETE ON type_items
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('content.cards', 'id');
CREATE TRIGGER type_items_doc_updated AFTER UPDATE ON type_items
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_rows_changed('id');
CREATE TRIGGER type_items_doc_deleted AFTER DELETE ON type_items
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_rows_changed('id');
