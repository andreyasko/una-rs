-- Server-driven pages and menus. A block row stores a block type and its
-- parameters, checked against the type when saved; it never names code to
-- run. UNA stored service-call strings and serialized PHP in its block rows.

CREATE TYPE page_layout AS ENUM ('single', 'sidebar_right', 'sidebar_left', 'three_columns');

CREATE TABLE pages (
    id         bigint PRIMARY KEY,
    -- Literal segments and `{name}` captures: `/posts/{id}`.
    uri        text NOT NULL UNIQUE
               CHECK (uri ~ '^(/|(/([a-z0-9-]+|\{[a-z_]+\}))+)$' AND char_length(uri) <= 200),
    layout     page_layout NOT NULL DEFAULT 'single',
    title      text NOT NULL DEFAULT '' CHECK (char_length(title) <= 200),
    -- A message key clients translate instead of `title`.
    title_key  text CHECK (title_key ~ '^[a-z0-9_.]{1,100}$'),
    -- Roles that may open it; NULL for everyone.
    visible_to text[],
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE page_blocks (
    id         bigint PRIMARY KEY,
    page_id    bigint NOT NULL REFERENCES pages (id) ON DELETE CASCADE,
    cell       text NOT NULL,
    position   integer NOT NULL,
    kind       text NOT NULL CHECK (kind ~ '^[a-z_]+\.[a-z_]+$'),
    params     jsonb NOT NULL DEFAULT '{}',
    title      text NOT NULL DEFAULT '' CHECK (char_length(title) <= 200),
    title_key  text CHECK (title_key ~ '^[a-z0-9_.]{1,100}$'),
    visible_to text[],
    -- `web`, `native`; NULL for both.
    platforms  text[],
    enabled    boolean NOT NULL DEFAULT true,
    UNIQUE (page_id, cell, position)
);

CREATE TABLE menus (
    name       text PRIMARY KEY CHECK (name ~ '^[a-z0-9_]{1,48}$'),
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE menu_items (
    id         bigint PRIMARY KEY,
    menu       text NOT NULL REFERENCES menus (name) ON DELETE CASCADE,
    parent_id  bigint REFERENCES menu_items (id) ON DELETE CASCADE,
    position   integer NOT NULL,
    label      text NOT NULL CHECK (char_length(label) BETWEEN 1 AND 100),
    label_key  text CHECK (label_key ~ '^[a-z0-9_.]{1,100}$'),
    icon       text CHECK (icon ~ '^[a-z0-9-]{1,40}$'),
    -- {"type": "route", "path": ...}, {"type": "url", "href": ...} or
    -- {"type": "action", "action": ...}; checked when saved.
    target     jsonb NOT NULL,
    visible_to text[],
    platforms  text[],
    enabled    boolean NOT NULL DEFAULT true
);
CREATE INDEX menu_items_menu ON menu_items (menu, parent_id, position);

-- A starting site. Studio edits it; nothing in code depends on these rows.
INSERT INTO pages (id, uri, layout, title_key, visible_to) VALUES
    (1, '/', 'sidebar_right', 'page.home', NULL),
    (2, '/explore', 'sidebar_right', 'page.explore', NULL),
    (3, '/posts', 'single', 'page.posts', NULL),
    (4, '/posts/{id}', 'single', 'page.post', NULL),
    (5, '/discussions', 'sidebar_left', 'page.discussions', NULL),
    (6, '/discussions/{id}', 'sidebar_right', 'page.discussion', NULL),
    (7, '/groups', 'single', 'page.groups', NULL),
    (8, '/groups/{id}', 'sidebar_right', 'page.group', NULL),
    (9, '/profiles/{id}', 'sidebar_right', 'page.profile', NULL),
    (10, '/notifications', 'single', 'page.notifications', '{member}');

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key) VALUES
    (1, 1, 'main', 0, 'timeline.for_you', '{"limit": 20}', NULL),
    (2, 1, 'side', 0, 'timeline.hot', '{"limit": 5}', 'block.hot'),
    (3, 1, 'side', 1, 'discussions.list', '{"limit": 5}', 'block.discussions'),
    (4, 2, 'main', 0, 'timeline.public', '{"limit": 20}', NULL),
    (5, 2, 'side', 0, 'groups.list', '{"limit": 5}', 'block.groups'),
    (6, 3, 'main', 0, 'posts.list', '{}', NULL),
    (7, 4, 'main', 0, 'posts.view', '{}', NULL),
    (8, 4, 'main', 1, 'social.comments', '{}', 'block.comments'),
    (9, 5, 'side', 0, 'discussions.categories', '{}', 'block.categories'),
    (10, 5, 'main', 0, 'discussions.list', '{}', NULL),
    (11, 6, 'main', 0, 'discussions.view', '{}', NULL),
    (12, 6, 'main', 1, 'social.comments', '{}', 'block.replies'),
    (13, 6, 'side', 0, 'discussions.participants', '{}', 'block.participants'),
    (14, 7, 'main', 0, 'groups.list', '{}', NULL),
    (15, 8, 'main', 0, 'groups.view', '{}', NULL),
    (16, 8, 'main', 1, 'timeline.profile', '{}', NULL),
    (17, 9, 'main', 0, 'identity.profile', '{}', NULL),
    (18, 9, 'main', 1, 'timeline.profile', '{}', NULL),
    (19, 10, 'main', 0, 'notify.list', '{}', NULL);

INSERT INTO menus (name) VALUES ('main'), ('account');

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to) VALUES
    (1, 'main', 0, 'Home', 'menu.home', 'home', '{"type": "route", "path": "/"}', NULL),
    (2, 'main', 1, 'Explore', 'menu.explore', 'compass', '{"type": "route", "path": "/explore"}', NULL),
    (3, 'main', 2, 'Posts', 'menu.posts', 'file-text', '{"type": "route", "path": "/posts"}', NULL),
    (4, 'main', 3, 'Discussions', 'menu.discussions', 'messages-square', '{"type": "route", "path": "/discussions"}', NULL),
    (5, 'main', 4, 'Groups', 'menu.groups', 'users', '{"type": "route", "path": "/groups"}', NULL),
    (6, 'account', 0, 'Notifications', 'menu.notifications', 'bell', '{"type": "route", "path": "/notifications"}', '{member}'),
    (7, 'account', 1, 'Sign out', 'menu.sign_out', 'log-out', '{"type": "action", "action": "sign_out"}', '{member}'),
    (8, 'account', 2, 'Sign in', 'menu.sign_in', 'log-in', '{"type": "action", "action": "sign_in"}', '{guest}'),
    (9, 'account', 3, 'Sign up', 'menu.sign_up', 'user-plus', '{"type": "action", "action": "sign_up"}', '{guest}');
