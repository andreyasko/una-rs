-- Profile fields as data, as UNA's forms keep them in `sys_form_inputs`
-- with their pre-lists: what a person's or an organization's profile may
-- say beyond its name, handle and description. Definitions are rows, never
-- columns: nothing alters a table when an admin adds a field. Their values
-- are in `profile_field_values` (the next migration).

-- A list of choices for select, radio and multi-choice fields, UNA's
-- `sys_form_pre_lists`. Each value's label is the catalog's
-- `list.<key>.<value>`.
CREATE TABLE field_lists (
    -- UNA's keys as they are (`Sex`, `Country`), so imported fields name
    -- the same lists.
    key        text PRIMARY KEY CHECK (key ~ '^[A-Za-z][A-Za-z0-9_]{0,63}$'),
    -- `identity` for the lists the platform brings, `custom` for an admin's.
    module     text NOT NULL CHECK (module ~ '^[a-z][a-z0-9_]{0,31}$'),
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE field_list_values (
    list_key text NOT NULL REFERENCES field_lists (key) ON DELETE CASCADE,
    -- What a value row stores and a client sends: UNA's `Value`.
    value    text NOT NULL CHECK (value ~ '^[A-Za-z0-9_-]{1,64}$'),
    position integer NOT NULL,
    PRIMARY KEY (list_key, value)
);

CREATE TYPE field_type AS ENUM (
    'text', 'textarea', 'rich_text', 'number', 'date', 'datetime', 'boolean',
    'select', 'radio', 'multi_select', 'checkboxes', 'range'
);

CREATE TABLE field_defs (
    id                 bigint PRIMARY KEY,
    -- Which profiles have the field. The column is generic so groups and
    -- content kinds can have fields later.
    form               text NOT NULL CHECK (form IN ('person', 'organization')),
    -- What clients send and the catalog key's last part (`form.fields.<name>`).
    name               text NOT NULL CHECK (name ~ '^[a-z][a-z0-9_]{0,31}$'),
    type               field_type NOT NULL,
    list_key           text REFERENCES field_lists (key),
    -- Checks on a value (lengths, a pattern, bounds, an age range), decoded
    -- by the server into its typed rules; a field whose rules don't decode
    -- is left out rather than checked loosely.
    rules              jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(rules) = 'object'),
    -- A value must be given where the form shows the field: at sign-up, and
    -- an edit may not clear it.
    required           boolean NOT NULL DEFAULT false,
    -- No two profiles may have the same value (UNA's `unique`).
    unique_values      boolean NOT NULL DEFAULT false,
    -- Where the field appears: the sign-up and new-profile forms, the edit
    -- form, the profile's info and its card. None: hidden.
    displays           text[] NOT NULL DEFAULT '{}'
                       CHECK (displays <@ ARRAY['signup', 'edit', 'info', 'card']),
    -- Roles that see the field in info and on cards; none means everyone.
    visible_to         text[] NOT NULL DEFAULT '{}',
    -- Who sees a value unless its owner chooses otherwise, and whether the
    -- owner may (UNA's per-field `privacy`).
    audience_default   audience NOT NULL DEFAULT 'public' CHECK (audience_default <> 'context'),
    audience_choosable boolean NOT NULL DEFAULT false,
    -- Values may be searched for, where their audience lets anyone signed in see them.
    searchable         boolean NOT NULL DEFAULT false,
    position           integer NOT NULL DEFAULT 0,
    -- `identity` for UNA's standard fields, which may be hidden but not
    -- deleted; `custom` for an admin's.
    module             text NOT NULL CHECK (module ~ '^[a-z][a-z0-9_]{0,31}$'),
    created_at         timestamptz NOT NULL DEFAULT now(),
    updated_at         timestamptz NOT NULL DEFAULT now(),
    -- A deleted field is a tombstone until its values are gone.
    deleted_at         timestamptz,
    -- Choice fields name their list; no other field has one.
    CHECK ((type IN ('select', 'radio', 'multi_select', 'checkboxes')) = (list_key IS NOT NULL)),
    -- One value per profile that can be compared as it is.
    CHECK (NOT unique_values OR type IN ('text', 'number', 'date', 'select', 'radio'))
);

CREATE UNIQUE INDEX field_defs_form_name ON field_defs (form, name) WHERE deleted_at IS NULL;
-- Deleting a list reads the definitions that name it.
CREATE INDEX field_defs_list_key ON field_defs (list_key) WHERE list_key IS NOT NULL;

-- Every server keeps the definitions and lists in memory. Whatever path
-- changes them (the API, the importer, SQL by hand) tells every server to
-- read them again.
CREATE FUNCTION fields_definitions_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('una_changes', 'ext:fields.definitions');
    RETURN NULL;
END $$;

CREATE TRIGGER field_lists_changed AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE ON field_lists
    FOR EACH STATEMENT EXECUTE FUNCTION fields_definitions_changed();
CREATE TRIGGER field_list_values_changed AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE ON field_list_values
    FOR EACH STATEMENT EXECUTE FUNCTION fields_definitions_changed();
CREATE TRIGGER field_defs_changed AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE ON field_defs
    FOR EACH STATEMENT EXECUTE FUNCTION fields_definitions_changed();

-- UNA's lists for its standard fields: `Sex` and `Country` from the
-- system, and the persons' and organizations' own. UNA's empty "Not
-- specified" and "Please select" entries are left out: a field without a
-- value says that.
INSERT INTO field_lists (key, module) VALUES
    ('Sex', 'identity'),
    ('Country', 'identity'),
    ('bx_organizations_cats', 'identity');

INSERT INTO field_list_values (list_key, value, position) VALUES
    ('Sex', '1', 2),
    ('Sex', '2', 3),
    ('Country', 'AF', 1),
    ('Country', 'AX', 2),
    ('Country', 'AL', 3),
    ('Country', 'DZ', 4),
    ('Country', 'AS', 5),
    ('Country', 'AD', 6),
    ('Country', 'AO', 7),
    ('Country', 'AI', 8),
    ('Country', 'AQ', 9),
    ('Country', 'AG', 10),
    ('Country', 'AR', 11),
    ('Country', 'AM', 12),
    ('Country', 'AW', 13),
    ('Country', 'AU', 14),
    ('Country', 'AT', 15),
    ('Country', 'AZ', 16),
    ('Country', 'BH', 17),
    ('Country', 'BD', 18),
    ('Country', 'BB', 19),
    ('Country', 'BY', 20),
    ('Country', 'BE', 21),
    ('Country', 'BZ', 22),
    ('Country', 'BJ', 23),
    ('Country', 'BM', 24),
    ('Country', 'BT', 25),
    ('Country', 'BO', 26),
    ('Country', 'BA', 27),
    ('Country', 'BW', 28),
    ('Country', 'BV', 29),
    ('Country', 'BR', 30),
    ('Country', 'IO', 31),
    ('Country', 'VG', 32),
    ('Country', 'BN', 33),
    ('Country', 'BG', 34),
    ('Country', 'BF', 35),
    ('Country', 'MM', 36),
    ('Country', 'BI', 37),
    ('Country', 'KH', 38),
    ('Country', 'CM', 39),
    ('Country', 'CA', 40),
    ('Country', 'CV', 41),
    ('Country', 'KY', 42),
    ('Country', 'CF', 43),
    ('Country', 'TD', 44),
    ('Country', 'CL', 45),
    ('Country', 'CN', 46),
    ('Country', 'CX', 47),
    ('Country', 'CC', 48),
    ('Country', 'CO', 49),
    ('Country', 'KM', 50),
    ('Country', 'CD', 51),
    ('Country', 'CG', 52),
    ('Country', 'CK', 53),
    ('Country', 'CR', 54),
    ('Country', 'CI', 55),
    ('Country', 'HR', 56),
    ('Country', 'CU', 57),
    ('Country', 'CY', 58),
    ('Country', 'CZ', 59),
    ('Country', 'DK', 60),
    ('Country', 'DJ', 61),
    ('Country', 'DM', 62),
    ('Country', 'DO', 63),
    ('Country', 'TL', 64),
    ('Country', 'EC', 65),
    ('Country', 'EG', 66),
    ('Country', 'SV', 67),
    ('Country', 'GQ', 68),
    ('Country', 'ER', 69),
    ('Country', 'EE', 70),
    ('Country', 'ET', 71),
    ('Country', 'FK', 72),
    ('Country', 'FO', 73),
    ('Country', 'FJ', 74),
    ('Country', 'FI', 75),
    ('Country', 'FR', 76),
    ('Country', 'GF', 77),
    ('Country', 'PF', 78),
    ('Country', 'TF', 79),
    ('Country', 'GA', 80),
    ('Country', 'GE', 81),
    ('Country', 'DE', 82),
    ('Country', 'GH', 83),
    ('Country', 'GI', 84),
    ('Country', 'GR', 85),
    ('Country', 'GL', 86),
    ('Country', 'GD', 87),
    ('Country', 'GP', 88),
    ('Country', 'GU', 89),
    ('Country', 'GT', 90),
    ('Country', 'GG', 91),
    ('Country', 'GN', 92),
    ('Country', 'GW', 93),
    ('Country', 'GY', 94),
    ('Country', 'HT', 95),
    ('Country', 'HM', 96),
    ('Country', 'VA', 97),
    ('Country', 'HN', 98),
    ('Country', 'HK', 99),
    ('Country', 'HU', 100),
    ('Country', 'IS', 101),
    ('Country', 'IN', 102),
    ('Country', 'ID', 103),
    ('Country', 'IR', 104),
    ('Country', 'IQ', 105),
    ('Country', 'IE', 106),
    ('Country', 'IM', 107),
    ('Country', 'IL', 108),
    ('Country', 'IT', 109),
    ('Country', 'JM', 110),
    ('Country', 'JP', 111),
    ('Country', 'JE', 112),
    ('Country', 'JO', 113),
    ('Country', 'KZ', 114),
    ('Country', 'KE', 115),
    ('Country', 'KI', 116),
    ('Country', 'KP', 117),
    ('Country', 'KR', 118),
    ('Country', 'KW', 119),
    ('Country', 'KG', 120),
    ('Country', 'LA', 121),
    ('Country', 'LV', 122),
    ('Country', 'LB', 123),
    ('Country', 'LS', 124),
    ('Country', 'LR', 125),
    ('Country', 'LY', 126),
    ('Country', 'LI', 127),
    ('Country', 'LT', 128),
    ('Country', 'LU', 129),
    ('Country', 'MO', 130),
    ('Country', 'MK', 131),
    ('Country', 'MG', 132),
    ('Country', 'MW', 133),
    ('Country', 'MY', 134),
    ('Country', 'MV', 135),
    ('Country', 'ML', 136),
    ('Country', 'MT', 137),
    ('Country', 'MH', 138),
    ('Country', 'MQ', 139),
    ('Country', 'MR', 140),
    ('Country', 'MU', 141),
    ('Country', 'YT', 142),
    ('Country', 'MX', 143),
    ('Country', 'FM', 144),
    ('Country', 'MD', 145),
    ('Country', 'MC', 146),
    ('Country', 'MN', 147),
    ('Country', 'ME', 148),
    ('Country', 'MS', 149),
    ('Country', 'MA', 150),
    ('Country', 'MZ', 151),
    ('Country', 'NA', 152),
    ('Country', 'NR', 153),
    ('Country', 'NP', 154),
    ('Country', 'NL', 155),
    ('Country', 'AN', 156),
    ('Country', 'NC', 157),
    ('Country', 'NZ', 158),
    ('Country', 'NI', 159),
    ('Country', 'NE', 160),
    ('Country', 'NG', 161),
    ('Country', 'NU', 162),
    ('Country', 'NF', 163),
    ('Country', 'MP', 164),
    ('Country', 'NO', 165),
    ('Country', 'OM', 166),
    ('Country', 'PK', 167),
    ('Country', 'PW', 168),
    ('Country', 'PS', 169),
    ('Country', 'PA', 170),
    ('Country', 'PG', 171),
    ('Country', 'PY', 172),
    ('Country', 'PE', 173),
    ('Country', 'PH', 174),
    ('Country', 'PN', 175),
    ('Country', 'PL', 176),
    ('Country', 'PT', 177),
    ('Country', 'PR', 178),
    ('Country', 'QA', 179),
    ('Country', 'RE', 180),
    ('Country', 'RO', 181),
    ('Country', 'RU', 182),
    ('Country', 'RW', 183),
    ('Country', 'SH', 184),
    ('Country', 'KN', 185),
    ('Country', 'LC', 186),
    ('Country', 'PM', 187),
    ('Country', 'VC', 188),
    ('Country', 'BL', 189),
    ('Country', 'MF', 190),
    ('Country', 'WS', 191),
    ('Country', 'SM', 192),
    ('Country', 'ST', 193),
    ('Country', 'SA', 194),
    ('Country', 'SN', 195),
    ('Country', 'RS', 196),
    ('Country', 'SC', 197),
    ('Country', 'SL', 198),
    ('Country', 'SG', 199),
    ('Country', 'SK', 200),
    ('Country', 'SI', 201),
    ('Country', 'SB', 202),
    ('Country', 'SO', 203),
    ('Country', 'ZA', 204),
    ('Country', 'GS', 205),
    ('Country', 'ES', 206),
    ('Country', 'LK', 207),
    ('Country', 'SD', 208),
    ('Country', 'SR', 209),
    ('Country', 'SJ', 210),
    ('Country', 'SZ', 211),
    ('Country', 'SE', 212),
    ('Country', 'CH', 213),
    ('Country', 'SY', 214),
    ('Country', 'TW', 215),
    ('Country', 'TJ', 216),
    ('Country', 'TZ', 217),
    ('Country', 'TH', 218),
    ('Country', 'BS', 219),
    ('Country', 'GM', 220),
    ('Country', 'TG', 221),
    ('Country', 'TK', 222),
    ('Country', 'TO', 223),
    ('Country', 'TT', 224),
    ('Country', 'TN', 225),
    ('Country', 'TR', 226),
    ('Country', 'TM', 227),
    ('Country', 'TC', 228),
    ('Country', 'TV', 229),
    ('Country', 'UG', 230),
    ('Country', 'UA', 231),
    ('Country', 'AE', 232),
    ('Country', 'GB', 233),
    ('Country', 'US', 234),
    ('Country', 'UM', 235),
    ('Country', 'UY', 236),
    ('Country', 'UZ', 237),
    ('Country', 'VU', 238),
    ('Country', 'VE', 239),
    ('Country', 'VN', 240),
    ('Country', 'VI', 241),
    ('Country', 'WF', 242),
    ('Country', 'EH', 243),
    ('Country', 'YE', 244),
    ('Country', 'ZM', 245),
    ('Country', 'ZW', 246),
    ('bx_organizations_cats', '1', 1),
    ('bx_organizations_cats', '2', 2),
    ('bx_organizations_cats', '3', 3),
    ('bx_organizations_cats', '4', 4),
    ('bx_organizations_cats', '5', 5),
    ('bx_organizations_cats', '6', 6),
    ('bx_organizations_cats', '7', 7),
    ('bx_organizations_cats', '8', 8),
    ('bx_organizations_cats', '9', 9),
    ('bx_organizations_cats', '10', 10),
    ('bx_organizations_cats', '11', 11),
    ('bx_organizations_cats', '12', 12),
    ('bx_organizations_cats', '13', 13),
    ('bx_organizations_cats', '14', 14),
    ('bx_organizations_cats', '15', 15),
    ('bx_organizations_cats', '16', 16),
    ('bx_organizations_cats', '17', 17),
    ('bx_organizations_cats', '18', 18),
    ('bx_organizations_cats', '19', 19),
    ('bx_organizations_cats', '20', 20),
    ('bx_organizations_cats', '21', 21),
    ('bx_organizations_cats', '22', 22),
    ('bx_organizations_cats', '23', 23),
    ('bx_organizations_cats', '24', 24),
    ('bx_organizations_cats', '25', 25),
    ('bx_organizations_cats', '26', 26),
    ('bx_organizations_cats', '27', 27),
    ('bx_organizations_cats', '28', 28),
    ('bx_organizations_cats', '29', 29),
    ('bx_organizations_cats', '30', 30),
    ('bx_organizations_cats', '31', 31),
    ('bx_organizations_cats', '32', 32),
    ('bx_organizations_cats', '33', 33),
    ('bx_organizations_cats', '34', 34),
    ('bx_organizations_cats', '35', 35);

-- UNA's standard fields of persons and organizations that una-rs doesn't
-- already keep on the profile (the name, the description and the
-- pictures are profile columns; location comes later). Names, types,
-- requirement, order and the displays they are switched on in are UNA's
-- (`modules/boonex/persons` and `organizations`, `install.sql`); UNA turns
-- per-field privacy off for all of them, and its last name is switched
-- off in every display, so it is hidden here. UNA marks the birthday
-- required but its age check lets it be empty, so it isn't required here.
-- Two differences: the organization's category is not required, so
-- organizations can still be made by clients that don't send fields yet,
-- and the join approval switch is hidden, una-rs's organizations having no
-- members to approve yet.
INSERT INTO field_defs (id, form, name, type, list_key, rules, required, displays, position, module) VALUES
    (1, 'person', 'gender', 'select', 'Sex', '{}', false, '{signup,edit,info}', 2, 'identity'),
    (2, 'person', 'birthday', 'date', NULL, '{"min_age": 18, "max_age": 99}', false, '{signup,edit,info}', 3, 'identity'),
    (3, 'person', 'last_name', 'text', NULL, '{}', true, '{}', 5, 'identity'),
    (4, 'organization', 'org_cat', 'select', 'bx_organizations_cats', '{}', false, '{signup,edit,info}', 4, 'identity'),
    (5, 'organization', 'join_confirmation', 'boolean', NULL, '{}', false, '{}', 7, 'identity');
