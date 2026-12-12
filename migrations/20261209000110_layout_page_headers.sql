-- Page sections, configurable page headers/covers, and menu item emphasis.
--
-- A section (`page_sections`) holds shared header defaults (title, icon,
-- cover, submenu tabs, actions menu, tab style/size, max visible actions,
-- and scoped search) that any page referencing it inherits unless overridden.
-- Menu items gain `emphasis` (`default`, `primary`, `icon`, `overflow`) so
-- page action bars can pin primary CTAs and collapse overflow items into a
-- More menu deterministically without layout thrashing.

CREATE TABLE page_sections (
    name           text PRIMARY KEY CHECK (name ~ '^[a-z0-9_]{1,48}$'),
    title          text NOT NULL DEFAULT '' CHECK (char_length(title) <= 200),
    title_key      text CHECK (title_key ~ '^[a-z0-9_.]{1,100}$'),
    icon           text CHECK (icon ~ '^[a-z0-9-]{1,40}$'),
    submenu        text REFERENCES menus (name) ON DELETE SET NULL,
    actions_menu   text REFERENCES menus (name) ON DELETE SET NULL,
    cover_media_id bigint REFERENCES media (id) ON DELETE SET NULL,
    design         jsonb NOT NULL DEFAULT '{}',
    updated_at     timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX page_sections_submenu_idx ON page_sections (submenu) WHERE submenu IS NOT NULL;
CREATE INDEX page_sections_actions_menu_idx ON page_sections (actions_menu) WHERE actions_menu IS NOT NULL;
CREATE INDEX page_sections_cover_media_idx ON page_sections (cover_media_id) WHERE cover_media_id IS NOT NULL;

CREATE TRIGGER page_sections_changed AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE ON page_sections
    FOR EACH STATEMENT EXECUTE FUNCTION layout_changed();

ALTER TABLE pages
    ADD COLUMN section        text REFERENCES page_sections (name) ON DELETE SET NULL,
    ADD COLUMN actions_menu   text REFERENCES menus (name) ON DELETE SET NULL,
    ADD COLUMN icon           text CHECK (icon ~ '^[a-z0-9-]{1,40}$'),
    ADD COLUMN cover_media_id bigint REFERENCES media (id) ON DELETE SET NULL;

CREATE INDEX pages_section_idx ON pages (section) WHERE section IS NOT NULL;
CREATE INDEX pages_actions_menu_idx ON pages (actions_menu) WHERE actions_menu IS NOT NULL;
CREATE INDEX pages_cover_media_idx ON pages (cover_media_id) WHERE cover_media_id IS NOT NULL;

ALTER TABLE menu_items
    ADD COLUMN emphasis text NOT NULL DEFAULT 'default'
        CHECK (emphasis IN ('default', 'primary', 'icon', 'overflow'));

-- Module action menus for section page headers.
INSERT INTO menus (name) VALUES
    ('discussions'),
    ('discussions_actions'),
    ('posts_actions'),
    ('groups_actions'),
    ('events_actions'),
    ('photos_actions'),
    ('videos_actions'),
    ('files_actions'),
    ('albums_actions')
ON CONFLICT DO NOTHING;

-- Discussions section tabs (underline by default) and module primary actions.
INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to, emphasis) VALUES
    (310, 'discussions', 0, 'All', 'menu.discussions.all', NULL, '{"type": "route", "path": "/discussions"}', NULL, 'default'),
    (311, 'discussions', 1, 'Popular', 'menu.discussions.popular', NULL, '{"type": "route", "path": "/discussions/popular"}', NULL, 'default'),
    (312, 'discussions', 2, 'Unanswered', 'menu.discussions.unanswered', NULL, '{"type": "route", "path": "/discussions/unanswered"}', NULL, 'default'),
    (320, 'discussions_actions', 0, 'Start a discussion', 'menu.new_discussion', 'message-square-plus', '{"type": "route", "path": "/discussions/new"}', '{member}', 'primary'),
    (321, 'posts_actions', 0, 'Write a post', 'menu.new_post', 'square-pen', '{"type": "route", "path": "/posts/new"}', '{member}', 'primary'),
    (322, 'groups_actions', 0, 'Create a group', 'menu.new_group', 'users-round', '{"type": "route", "path": "/groups/new"}', '{member}', 'primary'),
    (323, 'events_actions', 0, 'New event', 'page.new_event', 'calendar-plus', '{"type": "route", "path": "/events/new"}', '{member}', 'primary'),
    (324, 'photos_actions', 0, 'Add photos', 'menu.new_photos', 'image-plus', '{"type": "route", "path": "/photos/new"}', '{member}', 'primary'),
    (325, 'videos_actions', 0, 'Add a video', 'menu.new_video', 'video', '{"type": "route", "path": "/videos/new"}', '{member}', 'primary'),
    (326, 'files_actions', 0, 'Add files', 'menu.new_file', 'file-plus', '{"type": "route", "path": "/files/new"}', '{member}', 'primary'),
    (327, 'albums_actions', 0, 'Create an album', 'menu.new_album', 'images', '{"type": "route", "path": "/albums/new"}', '{member}', 'primary')
ON CONFLICT DO NOTHING;

-- Starter sections for built-in modules.
INSERT INTO page_sections (name, title_key, icon, submenu, actions_menu, design) VALUES
    ('discussions', 'page.discussions', 'messages-square', 'discussions', 'discussions_actions',
        '{"title_show": "all", "cover": "off", "cover_hidden_on": ["phone", "tablet"], "tabs_variant": "underline", "tabs_size": "md", "actions_max_visible": 3, "search_scope": "discussions"}'),
    ('explore', 'page.explore', 'compass', 'explore', NULL,
        '{"title_show": "all", "cover": "off", "cover_hidden_on": ["phone", "tablet"], "tabs_variant": "underline", "tabs_size": "md", "actions_max_visible": 3}'),
    ('posts', 'page.posts', 'file-text', NULL, 'posts_actions',
        '{"title_show": "all", "cover": "off", "cover_hidden_on": ["phone", "tablet"], "tabs_variant": "capsule", "tabs_size": "md", "actions_max_visible": 3, "search_scope": "posts"}'),
    ('groups', 'page.groups', 'users', NULL, 'groups_actions',
        '{"title_show": "all", "cover": "off", "cover_hidden_on": ["phone", "tablet"], "tabs_variant": "underline", "tabs_size": "md", "actions_max_visible": 3, "search_scope": "groups"}'),
    ('people', 'page.people', 'user', NULL, NULL,
        '{"title_show": "all", "cover": "off", "cover_hidden_on": ["phone", "tablet"], "tabs_variant": "underline", "tabs_size": "md", "actions_max_visible": 3, "search_scope": "people"}'),
    ('events', 'page.events', 'calendar', NULL, 'events_actions',
        '{"title_show": "all", "cover": "off", "cover_hidden_on": ["phone", "tablet"], "tabs_variant": "underline", "tabs_size": "md", "actions_max_visible": 3, "search_scope": "events"}'),
    ('photos', 'page.photos', 'camera', NULL, 'photos_actions',
        '{"title_show": "all", "cover": "off", "cover_hidden_on": ["phone", "tablet"], "tabs_variant": "underline", "tabs_size": "md", "actions_max_visible": 3}'),
    ('videos', 'page.videos', 'film', NULL, 'videos_actions',
        '{"title_show": "all", "cover": "off", "cover_hidden_on": ["phone", "tablet"], "tabs_variant": "underline", "tabs_size": "md", "actions_max_visible": 3}'),
    ('files', 'page.files', 'file', NULL, 'files_actions',
        '{"title_show": "all", "cover": "off", "cover_hidden_on": ["phone", "tablet"], "tabs_variant": "underline", "tabs_size": "md", "actions_max_visible": 3}'),
    ('albums', 'page.albums', 'images', NULL, 'albums_actions',
        '{"title_show": "all", "cover": "off", "cover_hidden_on": ["phone", "tablet"], "tabs_variant": "underline", "tabs_size": "md", "actions_max_visible": 3}')
ON CONFLICT DO NOTHING;

-- Additional Discussions section tab pages.
INSERT INTO pages (id, uri, layout, title_key, visible_to, section) VALUES
    (80, '/discussions/popular', 'sidebar_left', 'page.discussions.popular', NULL, 'discussions'),
    (81, '/discussions/unanswered', 'sidebar_left', 'page.discussions.unanswered', NULL, 'discussions')
ON CONFLICT DO NOTHING;

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key)
SELECT b.id, b.page_id, b.cell, b.position, b.kind, b.params::jsonb, b.title_key
FROM (VALUES
    (340, 80, '/discussions/popular', 'side', 0, 'discussions.categories', '{}', 'block.categories'),
    (341, 80, '/discussions/popular', 'main', 0, 'discussions.list', '{"sort": "top"}', NULL),
    (342, 81, '/discussions/unanswered', 'side', 0, 'discussions.categories', '{}', 'block.categories'),
    (343, 81, '/discussions/unanswered', 'main', 0, 'discussions.list', '{"filter": "unreplied"}', NULL)
) AS b (id, page_id, uri, cell, position, kind, params, title_key)
JOIN pages p ON p.id = b.page_id AND p.uri = b.uri
ON CONFLICT DO NOTHING;

-- Attach existing built-in browse pages to their sections when not already assigned.
UPDATE pages SET section = v.section
FROM (VALUES
    ('/discussions', 'discussions'),
    ('/explore', 'explore'),
    ('/updates', 'explore'),
    ('/trends', 'explore'),
    ('/posts', 'posts'),
    ('/groups', 'groups'),
    ('/people', 'people'),
    ('/events', 'events'),
    ('/photos', 'photos'),
    ('/videos', 'videos'),
    ('/files', 'files'),
    ('/albums', 'albums')
) AS v (uri, section)
WHERE pages.uri = v.uri AND pages.section IS NULL;
