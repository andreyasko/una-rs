-- Synthetic rows for the importer tests: invented people, text and files,
-- in the formats UNA writes them. Load after schema.sql.
--
-- Some rows are there to be skipped and explained (an account without an
-- email, a comment on a post that doesn't exist, a timeline event from a
-- module una-rs doesn't have); the comments say which.
--
-- UNA connects with an empty sql_mode, so columns it doesn't fill take
-- their implicit defaults; this file relies on that too.

SET SESSION sql_mode = '';
SET NAMES utf8mb4;

-- Languages and the names of categories. English is built into una-rs;
-- Russian and Hebrew (written right to left) are the site's own and come
-- with it; German is installed and switched off, so it doesn't.

INSERT INTO sys_localization_languages (ID, Name, Flag, Title, Direction, LanguageCountry, Enabled) VALUES
  (1, 'en', 'gb', 'English', 'LTR', 'en-GB', 1),
  (2, 'ru', 'ru', 'Русский', 'LTR', 'ru-RU', 1),
  (3, 'de', 'de', 'Deutsch', 'LTR', 'de-DE', 0),
  (4, 'he', 'il', 'עברית', 'RTL', 'he-IL', 1);

INSERT INTO sys_localization_keys (ID, IDCategory, `Key`) VALUES
  (1, 0, '_sys_please_select'),
  (2, 0, '_bx_posts_cat_Travel'),
  (3, 0, '_bx_posts_cat_Cooking'),
  (4, 0, '_bx_forum_cat_General'),
  (5, 0, '_bx_forum_cat_Staff_Room');

INSERT INTO sys_localization_strings (IDKey, IDLanguage, `String`) VALUES
  (1, 1, 'Please select'), (1, 2, 'Выберите'),
  (2, 1, 'Travel'), (2, 2, 'Путешествия'),
  (3, 1, 'Cooking'), (3, 2, 'Кулинария'),
  (4, 1, 'General'), (4, 2, 'Общее'),
  (5, 1, 'Staff room'), (5, 2, 'Учительская');

INSERT INTO sys_form_pre_values (id, `Key`, Value, `Order`, LKey) VALUES
  -- The empty placeholder UNA puts first; neither side counts it.
  (1, 'bx_posts_cats', '', 0, '_sys_please_select'),
  (2, 'bx_posts_cats', '1', 1, '_bx_posts_cat_Travel'),
  (3, 'bx_posts_cats', '2', 2, '_bx_posts_cat_Cooking'),
  (4, 'bx_forum_cats', '', 0, '_sys_please_select'),
  (5, 'bx_forum_cats', '1', 1, '_bx_forum_cat_General'),
  (6, 'bx_forum_cats', '2', 2, '_bx_forum_cat_Staff_Room');

-- Staff room: levels 7 and 8 (moderators and administrators) only.
INSERT INTO bx_forum_categories (category, visible_for_levels, icon) VALUES
  (1, 2147483647, ''),
  (2, 192, '');

-- Accounts. Passwords are sha1(md5(password) . salt), as UNA stores them:
-- Ada's is "correct horse", Brook's "battery staple". Their languages:
-- Brook's is Russian and Eli's Hebrew, which come; Flo's is German, which
-- the site switched off, and Cyrus has none, so both get the default.
-- Ada and Eli are operators (`role` 3, below their Studio roles).

INSERT INTO sys_accounts (id, profile_id, name, email, email_confirmed, password, salt, role, lang_id, added, changed, logged, locked) VALUES
  (1, 1, 'Ada', 'ada@example.test', 1, '820bdbaf7d2a6dc8b327872b554b5072990fa634', 's4ltAda', 3, 1, 1750000000, 1750000100, 1760000000, 0),
  (2, 2, 'Brook', 'Brook@Example.test', 1, '1487622412d4acfdf1fb4155516096b2dbb096f8', 'pepperB', 1, 2, 1750000200, 1750000200, 1759000000, 0),
  (3, 3, 'Cyrus', 'cyrus@example.test', 0, 'aa5e9e0e7c3bd0e7d4c9a8c3e8b5b7f1e0f2a3b4', 'saltC', 1, 0, 1750000300, 1750000300, 0, 0),
  (4, 4, 'Dana', 'dana@example.test', 1, 'bb5e9e0e7c3bd0e7d4c9a8c3e8b5b7f1e0f2a3b4', 'saltD', 1, 1, 1750000400, 1750000400, 0, 1),
  (5, 5, 'Eli', 'eli@example.test', 1, '', '', 3, 4, 1750000500, 1750000500, 0, 0),
  -- Skipped: no email.
  (6, 6, 'Ghost', '', 0, '', '', 1, 1, 1750000600, 1750000600, 0, 0),
  (7, 10, 'Flo', 'flo@example.test', 1, 'cc5e9e0e7c3bd0e7d4c9a8c3e8b5b7f1e0f2a3b4', 'saltF', 1, 3, 1750000700, 1750000700, 0, 0);

-- Profiles: people, three organizations and two groups. Profile 6 belongs
-- to the account without an email, so it and everything it wrote are
-- skipped. Organizations 11 and 12 are Brook's, there for their privacy
-- (below).

INSERT INTO sys_profiles (id, account_id, type, content_id, status) VALUES
  (1, 1, 'bx_persons', 1, 'active'),
  (2, 2, 'bx_persons', 2, 'active'),
  (3, 3, 'bx_persons', 3, 'active'),
  (4, 4, 'bx_persons', 4, 'active'),
  (5, 5, 'bx_persons', 5, 'pending'),
  (6, 6, 'bx_persons', 6, 'active'),
  (7, 1, 'bx_organizations', 1, 'active'),
  (8, 1, 'bx_groups', 1, 'active'),
  (9, 2, 'bx_groups', 2, 'active'),
  (10, 7, 'bx_persons', 7, 'active'),
  (11, 2, 'bx_organizations', 2, 'active'),
  (12, 2, 'bx_organizations', 3, 'active');

-- Every UNA account has a `system` profile (`content_id` its account's
-- id); the fixture gives Eli's one, which the importer brings as nothing.
INSERT INTO sys_profiles (id, account_id, type, content_id, status) VALUES
  (90, 5, 'system', 5, 'active');

INSERT INTO bx_persons_data (id, author, added, changed, fullname, description) VALUES
  (1, 1, 1750000000, 1750000100, 'Ada Quill', '<p>Walks the <b>north pier</b> every morning.</p>'),
  (2, 2, 1750000200, 1750000200, 'Brook Ferrier', 'Bakes bread at night.'),
  (3, 3, 1750000300, 1750000300, 'Cyrus Vale', ''),
  (4, 4, 1750000400, 1750000400, 'Dana Wren', 'Account locked in UNA.'),
  (5, 5, 1750000500, 1750000500, 'Eli Marsh', 'Waiting for approval.'),
  (6, 6, 1750000600, 1750000600, 'Ghost Writer', ''),
  (7, 10, 1750000700, 1750000700, '', 'No name given; imports as Member 10.');

INSERT INTO bx_organizations_data (id, author, added, changed, org_name, org_desc) VALUES
  (1, 1, 1750001000, 1750001000, 'Quill & Co', '<p>Maps and charts of the coast.</p>'),
  (2, 11, 1750001100, 1750001100, 'Night Bakery', 'Closed: its fans see what it posts.'),
  (3, 12, 1750001200, 0, 'Tide Table Society', 'Secret: only its fans find it.');

-- Who may see a profile and who may contact it (`allow_view_to`,
-- `allow_contact_to`; both '3', public, unless set). Brook is seen by
-- friends (set with his fields, below) and contacted by friends. Cyrus is
-- public and takes messages from no one ("me only"). Dana is seen by
-- selected friends and contacted by selected membership levels, neither of
-- which una-rs has: private, both. Eli is private (set with his fields,
-- below). Flo is seen by members. The bakery is closed ('c') and the
-- society secret ('s') and contacted by its fans. The society's row has no
-- time of change (`changed` 0), as rows UNA never edited have: a second
-- run must not take that for a change.
UPDATE bx_persons_data SET allow_contact_to = '5' WHERE id = 2;
UPDATE bx_persons_data SET allow_contact_to = '2' WHERE id = 3;
UPDATE bx_persons_data SET allow_view_to = '6', allow_contact_to = '9' WHERE id = 4;
UPDATE bx_persons_data SET allow_view_to = '4' WHERE id = 7;
UPDATE bx_organizations_data SET allow_view_to = 'c' WHERE id = 2;
UPDATE bx_organizations_data SET allow_view_to = 's', allow_contact_to = 'c' WHERE id = 3;

-- Group 8 is public; group 9 is closed and asks to approve new members.
INSERT INTO bx_groups_data (id, author, added, changed, group_name, group_desc, join_confirmation, allow_view_to) VALUES
  (1, 1, 1750002000, 1750002000, 'Harbour Walkers', 'Weekend walks along the coast.', 0, '3'),
  (2, 2, 1750002100, 1750002100, 'Night Bakers', '<p>Bread, <i>late</i>.</p>', 1, 'c');

-- Handles. Cyrus's URI is too short to be a handle.
INSERT INTO sys_seo_links (id, module, page_uri, param_name, param_value, uri, added) VALUES
  (1, 'bx_persons', 'view-persons-profile', 'id', '1', 'ada-quill', 1750000000),
  (2, 'bx_persons', 'view-persons-profile', 'id', '2', 'Brook-Ferrier', 1750000200),
  (3, 'bx_persons', 'view-persons-profile', 'id', '3', 'cy', 1750000300),
  (4, 'bx_organizations', 'view-organization-profile', 'id', '1', 'quill-and-co', 1750001000),
  (5, 'bx_groups', 'view-group-profile', 'id', '1', 'harbour-walkers', 1750002000),
  (6, 'bx_groups', 'view-group-profile', 'id', '2', 'night-bakers', 1750002100),
  (7, 'bx_posts', 'view-post', 'id', '1', 'walking-the-north-pier', 1750010000);

-- Membership levels: Brook premium until 2099, Cyrus an administrator
-- (level 8: staff among members, with no Studio), Flo's profile
-- suspended; Dana's premium expired and is ignored.
INSERT INTO sys_acl_levels_members (IDMember, IDLevel, DateStarts, DateExpires, State, TransactionID) VALUES
  (2, 9, '2025-06-01 00:00:00', '2099-01-01 00:00:00', '', ''),
  (3, 8, '2025-06-01 00:00:00', NULL, '', ''),
  (10, 6, '2025-06-01 00:00:00', NULL, '', ''),
  -- On Eli's `system` profile, which nobody acts as: no role.
  (90, 9, '2025-06-01 00:00:00', NULL, '', ''),
  (4, 9, '2019-01-01 00:00:00', '2020-01-01 00:00:00', '', '');

-- Studio roles, a mask of role ids (bit `1 << (id - 1)`): Ada, who
-- installed the site, is Master and Operator (3); Eli an operator with
-- UNA's `operator` role alone. The site made a third role, `editors`,
-- which nobody holds. The actions are UNA's install's, `use mcp` among
-- them, which una-rs has no part of Studio for.
INSERT INTO sys_std_roles (id, name, title, description, active, `order`) VALUES
  (1, 'master', '_adm_rl_txt_role_master', '_adm_rl_txt_role_master_dsc', 1, 1),
  (2, 'operator', '_adm_rl_txt_role_operator', '_adm_rl_txt_role_operator_dsc', 1, 2),
  (3, 'editors', 'Editors', '', 1, 3);
INSERT INTO sys_std_roles_members (account_id, role) VALUES
  (1, 3),
  (5, 2);
INSERT INTO sys_std_roles_actions (id, name, title, description) VALUES
  (1, 'manage roles', '_adm_rl_txt_action_manage_roles', '_adm_rl_txt_action_manage_roles_dsc'),
  (2, 'manage apps', '_adm_rl_txt_action_manage_apps', '_adm_rl_txt_action_manage_apps_dsc'),
  (3, 'use appearance', '_adm_rl_txt_action_use_appearance', '_adm_rl_txt_action_use_appearance_dsc'),
  (4, 'use structure', '_adm_rl_txt_action_use_structure', '_adm_rl_txt_action_use_structure_dsc'),
  (5, 'use content', '_adm_rl_txt_action_use_content', '_adm_rl_txt_action_use_content_dsc'),
  (6, 'use users', '_adm_rl_txt_action_use_users', '_adm_rl_txt_action_use_users_dsc'),
  (7, 'use configuration', '_adm_rl_txt_action_use_configuration', '_adm_rl_txt_action_use_configuration_dsc'),
  (8, 'use extensions', '_adm_rl_txt_action_use_extensions', '_adm_rl_txt_action_use_extensions_dsc'),
  (9, 'use integrations', '_adm_rl_txt_action_use_integrations', '_adm_rl_txt_action_use_integrations_dsc'),
  (10, 'use mcp', '_adm_rl_txt_action_use_mcp', '_adm_rl_txt_action_use_mcp_dsc');
INSERT INTO sys_std_roles_actions2roles (role_id, action_id) VALUES
  (1, 1), (1, 2), (1, 3), (1, 4), (1, 5), (1, 6), (1, 7), (1, 8), (1, 9), (1, 10),
  (2, 3), (2, 4), (2, 5), (2, 6), (2, 7), (2, 8), (2, 9), (2, 10),
  (3, 3), (3, 5);

-- Follows and friends. A friendship is a row each way, both mutual; a
-- request is one row, not mutual.

INSERT INTO sys_profiles_conn_subscriptions (id, initiator, content, added) VALUES
  (1, 2, 1, 1750003000),
  (2, 3, 1, 1750003100),
  (3, 1, 2, 1750003200),
  (4, 3, 8, 1750003300),
  -- Skipped: the follower wasn't imported.
  (5, 6, 1, 1750003400);

INSERT INTO sys_profiles_conn_friends (id, initiator, content, mutual, added) VALUES
  (1, 1, 2, 1, 1750003500),
  (2, 2, 1, 1, 1750003500),
  (3, 3, 1, 0, 1750003600);

-- Group members. Accepted fans have a row each way.
INSERT INTO bx_groups_fans (id, initiator, content, mutual, added) VALUES
  (1, 1, 8, 1, 1750002000),
  (2, 8, 1, 1, 1750002000),
  (3, 3, 8, 1, 1750004000),
  (4, 8, 3, 1, 1750004000),
  (5, 2, 9, 1, 1750002100),
  (6, 9, 2, 1, 1750002100),
  (7, 1, 9, 1, 1750004100),
  (8, 9, 1, 1, 1750004100),
  -- Asked to join the closed group; not approved yet.
  (9, 4, 9, 0, 1750004200),
  -- Skipped: the member wasn't imported.
  (10, 6, 8, 1, 1750004300),
  (11, 8, 6, 1, 1750004300);

-- Role bits: 1 administrator, 2 moderator.
INSERT INTO bx_groups_admins (id, group_profile_id, fan_id, role, added) VALUES
  (1, 9, 1, 1, 1750004100),
  (2, 8, 3, 2, 1750004000);

-- Posts. Guests may see 1 and 6 only: 2 is for members, 3 is in the
-- closed group, 4 awaits a moderator, 5 is scheduled for 2100, 8 is for
-- specific friends, 9 is for friends and 10 is hidden.

INSERT INTO bx_posts_posts (id, author, added, changed, published, title, cat, abstract, text, views, featured, allow_view_to, allow_comments, status, status_admin) VALUES
  (1, 1, 1750010000, 1750010500, 1750010000, 'Walking the north pier', 1, '', '<p>Start at the lighthouse and walk <b>north</b> until the planks end.</p>', 42, 1750011000, '3', 1, 'active', 'active'),
  (2, 2, 1750020000, 1750020000, 1750020000, 'Members: winter bread notes', 2, 'Rye, slowly.', '<p>Notes for members on winter baking.</p>', 7, 0, '4', 0, 'active', 'active'),
  (3, 1, 1750030000, 1750030000, 1750030000, 'Starter schedule for the bakers', 2, '', '<p>Feed the starter at six.</p>', 3, 0, '-9', 1, 'active', 'active'),
  (4, 3, 1750040000, 1750040000, 1750040000, 'Waiting for review', 1, '', '<p>A post a moderator hasn''t seen.</p>', 0, 0, '3', 1, 'active', 'pending'),
  (5, 2, 1750050000, 1750050000, 4102444800, 'Spring timetable', 1, '', '<p>Ferries from April.</p>', 0, 0, '3', 1, 'awaiting', 'active'),
  (6, -3, 1750060000, 1750060000, 1750060000, 'A note left without a name', 1, '', '<p>Someone keeps leaving shells on the bench.</p>', 5, 0, '3', 1, 'active', 'active'),
  -- Skipped: its author's profile was deleted.
  (7, 66, 1750070000, 1750070000, 1750070000, 'Ghost post', 1, '', '<p>Nobody will see this.</p>', 0, 0, '3', 1, 'active', 'active'),
  (8, 1, 1750080000, 1750080000, 1750080000, 'Just for a few friends', 1, '', '<p>Shared with a custom list.</p>', 0, 0, '6', 1, 'active', 'active'),
  (9, 2, 1750090000, 1750090000, 1750090000, 'Friends-only kitchen', 2, '', '<p>Recipes for friends.</p>', 0, 0, '5', 1, 'active', 'active'),
  (10, 3, 1750100000, 1750100000, 1750100000, 'Hidden draft', 1, '', '<p>Hidden by its author.</p>', 0, 0, '3', 1, 'hidden', 'active');

-- Post 8's "Specific friends": Brook, Ada's friend; Cyrus, who only asked
-- to be; Ghost, who isn't imported. Brook alone is picked here.
INSERT INTO sys_privacy_groups_custom (id, profile_id, content_id, object, group_id) VALUES
  (1, 1, 8, 'bx_posts_allow_view_to', 6);
INSERT INTO sys_privacy_groups_custom_members (group_id, member_id) VALUES
  (1, 2), (1, 3), (1, 6);

INSERT INTO bx_posts_cmts (cmt_id, cmt_parent_id, cmt_object_id, cmt_author_id, cmt_level, cmt_text, cmt_time, cmt_replies, cmt_pinned) VALUES
  (1, 0, 1, 2, 0, 'Lovely walk, the pier looked great.', 1750011000, 1, 0),
  (2, 1, 1, 1, 1, 'Thank you, Brook!', 1750011100, 0, 0),
  (3, 0, 1, 3, 0, '<p>Meet at the lighthouse at <b>nine</b>.</p>', 1750011200, 0, 1750011300),
  -- Skipped: the post doesn't exist.
  (4, 0, 999, 2, 0, 'A comment on nothing.', 1750011400, 0, 0),
  -- Skipped: the author wasn't imported.
  (5, 0, 1, 6, 0, 'Boo.', 1750011500, 0, 0),
  -- Skipped: nothing left once the markup is gone.
  (6, 0, 1, 2, 0, '<p> </p>', 1750011600, 0, 0),
  (7, 0, 3, 1, 0, 'Starter is bubbling.', 1750031000, 0, 0);

INSERT INTO bx_posts_reactions_track (id, object_id, author_id, reaction, value, date) VALUES
  (1, 1, 2, 'love', 1, 1750011000),
  (2, 1, 3, 'joy', 1, 1750011100),
  (3, 3, 1, 'like', 1, 1750031000),
  -- Skipped: the post doesn't exist.
  (4, 999, 2, 'like', 1, 1750011200);

-- Polls on a post: the second poll on post 1 and the poll on a missing
-- post are skipped, and so are their answers.
INSERT INTO bx_posts_polls (id, author_id, content_id, text) VALUES
  (1, 1, 1, 'Which pier next weekend?'),
  (2, 1, 1, 'A second poll on the same post'),
  (3, 1, 999, 'A poll on nothing');

INSERT INTO bx_posts_polls_answers (id, poll_id, title, votes, `order`) VALUES
  (1, 1, 'North pier', 1, 1),
  (2, 1, 'South pier', 1, 2),
  (3, 2, 'Yes', 0, 1),
  (4, 3, 'No', 0, 1);

INSERT INTO bx_posts_polls_answers_votes_track (id, object_id, author_id, value, date) VALUES
  (1, 1, 2, 1, 1750012000),
  (2, 2, 3, 1, 1750012100),
  -- Skipped: Brook already voted in this poll.
  (3, 2, 2, 1, 1750012200),
  -- Skipped: the answer wasn't imported.
  (4, 3, 1, 1, 1750012300);

INSERT INTO bx_posts_links (id, profile_id, media_id, url, title, text, added) VALUES
  (1, 1, 0, 'https://example.test/pier-history', 'A short history of the pier', '<p>Built in 1890.</p>', 1750010000),
  (2, 1, 0, 'javascript:alert(1)', 'Not a link', '', 1750010000);

INSERT INTO bx_posts_links2content (id, content_id, link_id) VALUES
  (1, 1, 1),
  -- Skipped: not a web address.
  (2, 1, 2),
  -- Skipped: the post doesn't exist.
  (3, 999, 1);

-- Discussions.

INSERT INTO bx_forum_discussions (id, author, added, changed, title, cat, text, views, featured, stick, `lock`, resolvable, resolved, allow_view_to, status, status_admin) VALUES
  (1, 1, 1750200000, 1750200500, 'Where should we meet?', 1, '<p>Cafe or lighthouse?</p>', 12, 0, 1, 0, 1, 1, '3', 'active', 'active'),
  (2, 2, 1750210000, 1750210000, 'Rota for December', 2, '<p>Who opens on Mondays?</p>', 4, 0, 0, 1, 0, 0, '3', 'active', 'active'),
  (3, 3, 1750220000, 1750220000, 'Flour order', 1, '<p>Fifty kilos?</p>', 2, 0, 0, 0, 0, 0, '-9', 'active', 'active'),
  -- Skipped: written by the profile that wasn't imported.
  (4, 6, 1750230000, 1750230000, 'Ghost thread', 1, '<p>Hello?</p>', 0, 0, 0, 0, 0, 0, '3', 'active', 'active');

INSERT INTO bx_forum_cmts (cmt_id, cmt_parent_id, cmt_object_id, cmt_author_id, cmt_level, cmt_text, cmt_time, cmt_replies) VALUES
  (1, 0, 1, 2, 0, 'The harbour cafe works for me.', 1750201000, 1),
  (2, 1, 1, 3, 1, 'Same here.', 1750201100, 0),
  (3, 0, 2, 1, 0, 'I can open on Mondays.', 1750211000, 0),
  -- Skipped: the discussion doesn't exist.
  (4, 0, 999, 2, 0, 'Lost reply.', 1750211100, 0);

INSERT INTO bx_forum_reactions_track (id, object_id, author_id, reaction, value, date) VALUES
  (1, 1, 3, 'like', 1, 1750201200);

INSERT INTO bx_forum_polls (id, author_id, content_id, text) VALUES
  (1, 1, 1, 'Best day for the meetup?');

INSERT INTO bx_forum_polls_answers (id, poll_id, title, votes, `order`) VALUES
  (1, 1, 'Friday', 0, 1),
  (2, 1, 'Sunday', 1, 2);

INSERT INTO bx_forum_polls_answers_votes_track (id, object_id, author_id, value, date) VALUES
  (1, 2, 1, 1, 1750202000);

INSERT INTO bx_forum_links (id, profile_id, media_id, url, title, text, added) VALUES
  (1, 1, 0, 'https://example.test/meetup-map', 'Meetup map', 'Where the cafe is.', 1750200000);

INSERT INTO bx_forum_links2content (id, content_id, link_id) VALUES
  (1, 1, 1);

-- Photos, videos, files and albums. Their files are in storage/, at
-- <storage table>/<path>.

INSERT INTO bx_photos_photos (id, profile_id, remote_id, path, file_name, mime_type, ext, size, added, modified, private) VALUES
  (1, 1, 'lighthouse0001', 'a/b/lighthouse.png', 'lighthouse.png', 'image/png', 'png', 78, 1750300000, 1750300000, 0);

INSERT INTO bx_photos_entries (id, author, added, changed, thumb, title, cat, text, views, featured, allow_view_to, status, status_admin) VALUES
  (1, 1, 1750300000, 1750300000, 1, 'Lighthouse at dusk', 0, '<p>Taken from the north pier.</p>', 9, 0, '3', 'active', 'active'),
  -- Skipped: no stored file.
  (2, 2, 1750310000, 1750310000, 2, 'Missing original', 0, '', 0, 0, '3', 'active', 'active');

INSERT INTO bx_photos_cmts (cmt_id, cmt_parent_id, cmt_object_id, cmt_author_id, cmt_level, cmt_text, cmt_time) VALUES
  (1, 0, 1, 2, 0, 'Great light.', 1750301000);

INSERT INTO bx_photos_reactions_track (id, object_id, author_id, reaction, value, date) VALUES
  (1, 1, 2, 'surprise', 1, 1750301100);

INSERT INTO bx_videos_videos (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
  (1, 1, 'ferry0001', 'a/b/ferry.mp4', 'ferry.mp4', 'video/mp4', 'mp4', 1000, '640x360', 1750320000, 1750320000, 0);

INSERT INTO bx_videos_entries (id, author, added, changed, thumb, poster, video_source, video, video_embed, title, cat, text, duration, views, allow_view_to, status, status_admin) VALUES
  (1, 2, 1750330000, 1750330000, 0, 0, 'embed', 0, 'https://www.youtube.com/watch?v=aqz-KE-bpKQ', 'Harbour timelapse', 0, '<p>A day in a minute.</p>', 60, 3, '3', 'active', 'active'),
  -- Skipped: its file isn't in storage.
  (2, 1, 1750320000, 1750320000, 0, 0, 'upload', 1, NULL, 'Ferry crossing', 0, '', 30, 0, '3', 'active', 'active'),
  -- Skipped: the embed isn't a web address.
  (3, 3, 1750340000, 1750340000, 0, 0, 'embed', 0, 'not a link', 'Broken embed', 0, '', 0, 0, '3', 'active', 'active');

INSERT INTO bx_videos_cmts (cmt_id, cmt_parent_id, cmt_object_id, cmt_author_id, cmt_level, cmt_text, cmt_time) VALUES
  (1, 0, 1, 1, 0, 'Watched it three times.', 1750331000);

INSERT INTO bx_videos_reactions_track (id, object_id, author_id, reaction, value, date) VALUES
  (1, 1, 3, 'love', 1, 1750331100);

INSERT INTO bx_files_files (id, profile_id, remote_id, path, file_name, mime_type, ext, size, added, modified, private) VALUES
  (1, 1, 'tides0001', 'a/b/tide-tables.pdf', 'tide-tables.pdf', 'application/pdf', 'pdf', 125, 1750350000, 1750350000, 0);

INSERT INTO bx_files_main (id, author, added, changed, file_id, title, cat, `desc`, views, featured, allow_view_to, status, status_admin, type, parent_folder_id) VALUES
  (1, 1, 1750350000, 1750350000, 1, '', 0, '<p>High and low water for November.</p>', 4, 0, '3', 'active', 'active', 'file', 2),
  -- Skipped: folders aren't imported.
  (2, 1, 1750349000, 1750349000, 0, 'Charts', 0, '', 0, 0, '3', 'active', 'active', 'folder', 0);

INSERT INTO bx_files_cmts (cmt_id, cmt_parent_id, cmt_object_id, cmt_author_id, cmt_level, cmt_text, cmt_time) VALUES
  (1, 0, 1, 3, 0, 'Saved for the trip.', 1750351000);

INSERT INTO bx_files_reactions_track (id, object_id, author_id, reaction, value, date) VALUES
  (1, 1, 2, 'like', 1, 1750351100);

-- Album 1 is public; album 2 is in the closed group.
INSERT INTO bx_albums_albums (id, author, added, changed, thumb, title, text, views, featured, allow_view_to, status, status_admin) VALUES
  (1, 1, 1750360000, 1750360000, 0, 'Harbour weekend', '<p>Two days by the sea.</p>', 6, 0, '3', 'active', 'active'),
  (2, 2, 1750370000, 1750370000, 0, 'Bakery opening', '', 1, 0, '-9', 'active', 'active');

INSERT INTO bx_albums_files (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, duration, added, modified, private) VALUES
  (1, 1, 'harbour0001', 'a/b/harbour.png', 'harbour.png', 'image/png', 'png', 78, '12x16', 0, 1750360100, 1750360100, 0),
  (2, 1, 'pier0001', 'a/b/pier.png', 'pier.png', 'image/png', 'png', 74, '8x8', 0, 1750360200, 1750360200, 0);

INSERT INTO bx_albums_files2albums (id, content_id, file_id, author, title, views, rate, votes, comments, featured, data, exif, `order`) VALUES
  (1, 1, 1, 1, 'Boats at rest', 2, 0, 0, 1, 0, '', '', 0),
  (2, 1, 2, 1, '', 1, 0, 0, 0, 0, '', '', 1),
  -- Skipped: the album doesn't exist.
  (3, 999, 1, 1, 'Orphan', 0, 0, 0, 0, 0, '', '', 0);

INSERT INTO bx_albums_cmts (cmt_id, cmt_parent_id, cmt_object_id, cmt_author_id, cmt_level, cmt_text, cmt_time) VALUES
  (1, 0, 1, 2, 0, 'What a weekend.', 1750361000);

INSERT INTO bx_albums_cmts_media (cmt_id, cmt_parent_id, cmt_object_id, cmt_author_id, cmt_level, cmt_text, cmt_time) VALUES
  (1, 0, 1, 3, 0, 'Which boat is yours?', 1750361100);

INSERT INTO bx_albums_reactions_track (id, object_id, author_id, reaction, value, date) VALUES
  (1, 1, 3, 'like', 1, 1750361200);

-- Timeline events. Content is PHP-serialized, as UNA writes it: a post's
-- text, or what a repost points at.

INSERT INTO bx_timeline_events (id, owner_id, `system`, type, action, object_id, object_owner_id, object_privacy_view, content, title, description, date, published, reacted, status, status_admin, pinned, sticked, promoted) VALUES
  -- The events of module items; their flags travel with the items.
  (1, 1, 1, 'bx_posts', 'added', 1, 1, '3', 'a:0:{}', '', '', 1750010000, 1750010000, 1750010000, 'active', 'active', 1750012000, 0, 0),
  (2, 9, 1, 'bx_posts', 'added', 3, 1, '-9', 'a:0:{}', '', '', 1750030000, 1750030000, 1750030000, 'active', 'active', 0, 0, 0),
  (3, 1, 1, 'bx_forum', 'added', 1, 1, '3', 'a:0:{}', '', '', 1750200000, 1750200000, 1750200000, 'active', 'active', 0, 1750200100, 0),
  -- Timeline posts: on one's own timeline, in the public group, on
  -- someone else's timeline (moved to its author's), empty (skipped),
  -- awaiting a moderator, in the closed group, and by the profile that
  -- wasn't imported (skipped).
  (4, 1, 0, 'timeline_common_post', '', 1, 1, '3', 'a:1:{s:4:"text";s:29:"Morning fog over the harbour.";}', 'Morning fog over the harbour.', '_bx_timeline_txt_user_added_sample', 1750400000, 1750400000, 1750400000, 'active', 'active', 0, 0, 1750400100),
  (5, 8, 0, 'timeline_common_post', '', 3, 3, '3', 'a:1:{s:4:"text";s:36:"Group walk on Saturday, all welcome.";}', 'Group walk on Saturday, all welcome.', '_bx_timeline_txt_user_added_sample', 1750410000, 1750410000, 1750410000, 'active', 'active', 0, 0, 0),
  (6, 1, 0, 'timeline_common_post', '', 2, 2, '3', 'a:1:{s:4:"text";s:34:"Ada, the pier photos made my week.";}', 'Ada, the pier photos made my week.', '_bx_timeline_txt_user_added_sample', 1750420000, 1750420000, 1750420000, 'active', 'active', 0, 0, 0),
  (7, 2, 0, 'timeline_common_post', '', 2, 2, '3', 'a:1:{s:4:"text";s:0:"";}', '', '', 1750430000, 1750430000, 1750430000, 'active', 'active', 0, 0, 0),
  (8, 3, 0, 'timeline_common_post', '', 3, 3, '3', 'a:1:{s:4:"text";s:21:"Awaiting a moderator.";}', 'Awaiting a moderator.', '_bx_timeline_txt_user_added_sample', 1750440000, 1750440000, 1750440000, 'active', 'pending', 0, 0, 0),
  (9, 9, 0, 'timeline_common_post', '', 2, 2, '-9', 'a:1:{s:4:"text";s:22:"Dough rests overnight.";}', 'Dough rests overnight.', '_bx_timeline_txt_user_added_sample', 1750450000, 1750450000, 1750450000, 'active', 'active', 0, 0, 0),
  (10, 6, 0, 'timeline_common_post', '', 6, 6, '3', 'a:1:{s:4:"text";s:44:"Posted by a profile that was never imported.";}', '', '', 1750460000, 1750460000, 1750460000, 'active', 'active', 0, 0, 0),
  -- Reposts of a post and of a timeline post; the third points at an
  -- event of a module una-rs doesn't have, so it's skipped.
  (11, 3, 0, 'timeline_common_repost', '', 3, 3, '3', 'a:4:{s:4:"type";s:8:"bx_posts";s:6:"action";s:5:"added";s:9:"object_id";i:1;s:5:"rdata";b:0;}', '', '', 1750470000, 1750470000, 1750470000, 'active', 'active', 0, 0, 0),
  (12, 2, 0, 'timeline_common_repost', '', 2, 2, '3', 'a:4:{s:4:"type";s:20:"timeline_common_post";s:6:"action";s:0:"";s:9:"object_id";i:4;s:5:"rdata";b:0;}', '', '', 1750480000, 1750480000, 1750480000, 'active', 'active', 0, 0, 0),
  (13, 1, 0, 'timeline_common_repost', '', 1, 1, '3', 'a:4:{s:4:"type";s:9:"bx_events";s:6:"action";s:5:"added";s:9:"object_id";i:1;s:5:"rdata";b:0;}', '', '', 1750490000, 1750490000, 1750490000, 'active', 'active', 0, 0, 0),
  -- Events of modules una-rs doesn't have: counted, not imported. The
  -- first is of an event the fixture doesn't have: no item's.
  (14, 1, 1, 'bx_events', 'added', 1, 1, '3', 'a:0:{}', '', '', 1750500000, 1750500000, 1750500000, 'active', 'active', 0, 0, 0),
  (15, 1, 1, 'sys_profiles_friends', 'connection_added', 2, 1, '3', 'a:0:{}', '', '', 1750003500, 1750003500, 1750003500, 'active', 'active', 0, 0, 0),
  (16, 1, 1, 'bx_photos', 'added', 1, 1, '3', 'a:0:{}', '', '', 1750300000, 1750300000, 1750300000, 'active', 'active', 0, 0, 0),
  (17, 2, 1, 'bx_videos', 'added', 1, 2, '3', 'a:0:{}', '', '', 1750330000, 1750330000, 1750330000, 'active', 'active', 0, 0, 0),
  (18, 1, 1, 'bx_files', 'added', 1, 1, '3', 'a:0:{}', '', '', 1750350000, 1750350000, 1750350000, 'active', 'active', 0, 0, 0),
  (19, 1, 1, 'bx_albums', 'added', 1, 1, '3', 'a:0:{}', '', '', 1750360000, 1750360000, 1750360000, 'active', 'active', 0, 0, 0);

INSERT INTO bx_timeline_polls (id, author_id, content_id, text) VALUES
  (1, 1, 4, 'Coffee or tea at the harbour?');

INSERT INTO bx_timeline_polls_answers (id, poll_id, title, votes, `order`) VALUES
  (1, 1, 'Coffee', 1, 1),
  (2, 1, 'Tea', 1, 2);

INSERT INTO bx_timeline_polls_answers_votes_track (id, object_id, author_id, value, date) VALUES
  (1, 1, 2, 1, 1750401000),
  (2, 2, 3, 1, 1750401100);

INSERT INTO bx_timeline_links (id, profile_id, media_id, url, title, text, added) VALUES
  (1, 1, 0, 'https://example.test/fog-report', 'Fog report', 'Visibility under 200 m.', 1750400000);

INSERT INTO bx_timeline_links2events (id, event_id, link_id) VALUES
  (1, 4, 1);

-- UNA's storages, each with the engine that keeps its files: all of them
-- in `storage/`, as a stock install has them. A reply's files are a
-- storage of their own in the discussions' table.
INSERT INTO sys_objects_storage (object, engine, params, token_life, cache_control, levels, table_files, ext_mode, ext_allow, ext_deny, quota_size, current_size, quota_number, current_number, max_file_size, ts) VALUES
  ('bx_photos_photos', 'Local', '', 360, 2592000, 3, 'bx_photos_photos', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0),
  ('bx_videos_videos', 'Local', '', 360, 2592000, 3, 'bx_videos_videos', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0),
  ('bx_files_files', 'Local', '', 360, 2592000, 3, 'bx_files_files', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0),
  ('bx_albums_files', 'Local', '', 360, 2592000, 3, 'bx_albums_files', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0),
  ('bx_persons_pictures', 'Local', '', 360, 2592000, 3, 'bx_persons_pictures', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0),
  ('bx_organizations_pics', 'Local', '', 360, 2592000, 3, 'bx_organizations_pics', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0),
  ('bx_groups_pics', 'Local', '', 360, 2592000, 3, 'bx_groups_pics', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0),
  ('bx_posts_covers', 'Local', '', 360, 2592000, 3, 'bx_posts_covers', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0),
  ('bx_posts_photos', 'Local', '', 360, 2592000, 3, 'bx_posts_photos', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0),
  ('bx_posts_videos', 'Local', '', 360, 2592000, 3, 'bx_posts_videos', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0),
  ('bx_posts_sounds', 'Local', '', 360, 2592000, 3, 'bx_posts_sounds', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0),
  ('bx_posts_files', 'Local', '', 360, 2592000, 3, 'bx_posts_files', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0),
  ('bx_forum_covers', 'Local', '', 360, 2592000, 3, 'bx_forum_covers', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0),
  ('bx_forum_photos', 'Local', '', 360, 2592000, 3, 'bx_forum_photos', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0),
  ('bx_forum_videos', 'Local', '', 360, 2592000, 3, 'bx_forum_videos', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0),
  ('bx_forum_files', 'Local', '', 360, 2592000, 3, 'bx_forum_files', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0),
  ('bx_forum_files_cmts', 'Local', '', 360, 2592000, 3, 'bx_forum_files', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0),
  ('bx_timeline_photos', 'Local', '', 360, 2592000, 3, 'bx_timeline_photos', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0),
  ('bx_timeline_videos', 'Local', '', 360, 2592000, 3, 'bx_timeline_videos', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0),
  ('bx_timeline_files', 'Local', '', 360, 2592000, 3, 'bx_timeline_files', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0),
  ('sys_images_editor', 'Local', '', 360, 2592000, 3, 'sys_images_editor', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0);

-- The files of profiles, posts, discussions and timeline posts. Their
-- storage rows name files in storage/, at <storage table>/<path>; the ones
-- that are there to be skipped say why.

-- Pictures and covers. A person's, an organization's and a group's are
-- files of one storage each, the picture and the cover alike. Ada and
-- Brook have both, Quill & Co too, the walkers a picture and the bakers a
-- cover. Skipped: Cyrus's file isn't in storage, Dana's is a PDF, Eli's
-- path leaves the storage directory (for a picture that exists), Ghost
-- isn't imported, and Flo's picture has no storage row.
INSERT INTO bx_persons_pictures (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
  (1, 1, 'personpic0001', 'a/b/ada-picture.png', 'ada.jpg', 'image/jpeg', 'jpg', 92, '20x20', 1750000010, 1750000010, 0),
  (2, 1, 'personpic0002', 'a/b/ada-cover.png', 'pier-at-dawn.jpg', 'image/jpeg', 'jpg', 96, '48x16', 1750000020, 1750000020, 0),
  (3, 2, 'personpic0003', 'a/b/brook-picture.png', 'brook.jpg', 'image/jpeg', 'jpg', 92, '20x20', 1750000210, 1750000210, 0),
  (4, 2, 'personpic0004', 'a/b/brook-cover.png', 'oven.jpg', 'image/jpeg', 'jpg', 96, '48x16', 1750000220, 1750000220, 0),
  (5, 6, 'personpic0005', 'a/b/brook-picture.png', 'ghost.jpg', 'image/jpeg', 'jpg', 92, '20x20', 1750000610, 1750000610, 0),
  (6, 3, 'personpic0006', 'a/b/cyrus-picture.png', 'cyrus.jpg', 'image/jpeg', 'jpg', 92, '20x20', 1750000310, 1750000310, 0),
  (7, 4, 'personpic0007', 'a/b/dana-scan.pdf', 'dana.jpg', 'image/jpeg', 'jpg', 125, '', 1750000410, 1750000410, 0),
  (8, 5, 'personpic0008', '../bx_photos_photos/a/b/lighthouse.png', 'eli.jpg', 'image/jpeg', 'jpg', 78, '16x12', 1750000510, 1750000510, 0);

UPDATE bx_persons_data SET picture = 1, cover = 2 WHERE id = 1;
UPDATE bx_persons_data SET picture = 3, cover = 4 WHERE id = 2;
UPDATE bx_persons_data SET picture = 6 WHERE id = 3;
UPDATE bx_persons_data SET picture = 7 WHERE id = 4;
UPDATE bx_persons_data SET picture = 8 WHERE id = 5;
UPDATE bx_persons_data SET picture = 5 WHERE id = 6;
UPDATE bx_persons_data SET picture = 9 WHERE id = 7;

INSERT INTO bx_organizations_pics (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
  (1, 7, 'orgpic0001', 'a/b/quill-picture.png', 'quill.jpg', 'image/jpeg', 'jpg', 92, '20x20', 1750001010, 1750001010, 0),
  (2, 7, 'orgpic0002', 'a/b/quill-cover.png', 'charts.jpg', 'image/jpeg', 'jpg', 96, '48x16', 1750001020, 1750001020, 0);

UPDATE bx_organizations_data SET picture = 1, cover = 2 WHERE id = 1;

INSERT INTO bx_groups_pics (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
  (1, 1, 'grouppic0001', 'a/b/walkers-picture.png', 'walkers.jpg', 'image/jpeg', 'jpg', 92, '20x20', 1750002010, 1750002010, 0),
  (2, 2, 'grouppic0002', 'a/b/bakers-cover.png', 'loaves.jpg', 'image/jpeg', 'jpg', 96, '48x16', 1750002110, 1750002110, 0);

UPDATE bx_groups_data SET picture = 1 WHERE id = 1;
UPDATE bx_groups_data SET cover = 2 WHERE id = 2;

-- Posts. Post 1 has a cover, two photos (the second uploaded later, so UNA
-- lists it first), a video whose file isn't in storage, a sound, a PDF and
-- a text file, which isn't a type uploads take. Post 2, for members, has a
-- photo; post 3, in the closed group, a cover. Post 7 isn't imported, so
-- neither are its cover and photo. Photo 5 was uploaded and never saved
-- with a post (`content_id` 0): UNA shows it nowhere. Photo 8 is Cyrus's
-- upload naming Ada's post 1, which anyone can make: UNA lists a post's
-- files of its owner alone, and so it is nobody's. Photo 9 is on post 6,
-- which Cyrus left without his name (`author` -3): its owner is still he.
-- Photo 10 is on post 4, which waits for a moderator.
INSERT INTO bx_posts_covers (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
  (1, 1, 'postcover0001', 'a/b/pier-cover.png', 'north-pier.png', 'image/png', 'png', 100, '32x18', 1750010001, 1750010001, 0),
  (2, 1, 'postcover0002', 'a/b/starter-cover.png', 'starter.png', 'image/png', 'png', 100, '32x18', 1750030001, 1750030001, 0),
  (3, 6, 'postcover0003', 'a/b/pier-cover.png', 'ghost.png', 'image/png', 'png', 100, '32x18', 1750070001, 1750070001, 0);

UPDATE bx_posts_posts SET thumb = 1 WHERE id = 1;
UPDATE bx_posts_posts SET thumb = 2 WHERE id = 3;
UPDATE bx_posts_posts SET thumb = 3 WHERE id = 7;

INSERT INTO bx_posts_photos (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
  (1, 1, 'postphoto0001', 'a/b/planks.png', 'planks.png', 'image/png', 'png', 90, '14x10', 1750010010, 1750010010, 0),
  (2, 1, 'postphoto0002', 'a/b/lighthouse-door.png', 'lighthouse-door.png', 'image/png', 'png', 90, '10x14', 1750010020, 1750010020, 0),
  (3, 2, 'postphoto0003', 'a/b/rye.png', 'rye.png', 'image/png', 'png', 90, '12x12', 1750020010, 1750020010, 0),
  (4, 6, 'postphoto0004', 'a/b/rye.png', 'ghost.png', 'image/png', 'png', 90, '12x12', 1750070010, 1750070010, 0),
  (5, 1, 'postphoto0005', 'a/b/rye.png', 'unsaved.png', 'image/png', 'png', 90, '12x12', 1750080010, 1750080010, 0),
  (8, 3, 'postphoto0008', 'a/b/rye.png', 'intruder.png', 'image/png', 'png', 90, '12x12', 1750010070, 1750010070, 0),
  (9, 3, 'postphoto0009', 'a/b/planks.png', 'shells-on-the-bench.png', 'image/png', 'png', 90, '14x10', 1750060010, 1750060010, 0),
  (10, 3, 'postphoto0010', 'a/b/rye.png', 'pending.png', 'image/png', 'png', 90, '12x12', 1750040010, 1750040010, 0);

INSERT INTO bx_posts_videos (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
  (1, 1, 'postvideo0001', 'a/b/pier-walk.mp4', 'pier-walk.mp4', 'video/mp4', 'mp4', 1000, '640x360', 1750010030, 1750010030, 0);

INSERT INTO bx_posts_sounds (id, profile_id, remote_id, path, file_name, mime_type, ext, size, added, modified, private) VALUES
  (1, 1, 'postsound0001', 'a/b/gulls.mp3', 'gulls.mp3', 'audio/mpeg', 'mp3', 1323, 1750010040, 1750010040, 0);

INSERT INTO bx_posts_files (id, profile_id, remote_id, path, file_name, mime_type, ext, size, added, modified, private) VALUES
  (1, 1, 'postfile0001', 'a/b/timetable.pdf', 'ferry-timetable.pdf', 'application/pdf', 'pdf', 125, 1750010050, 1750010050, 0),
  (2, 1, 'postfile0002', 'a/b/notes.txt', 'notes.txt', 'text/plain', 'txt', 17, 1750010060, 1750010060, 0);

-- Discussions. Discussion 1 has a cover, which una-rs's discussions don't
-- have and so comes first among its attachments, a photo and a PDF;
-- discussion 3, in the closed group, a photo. Discussion 4 isn't imported.
-- File 2 belongs to a reply: comments' files share the table and are told
-- apart by the ghost's `object`.
INSERT INTO bx_forum_covers (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
  (1, 1, 'forumcover0001', 'a/b/cafe.png', 'harbour-cafe.png', 'image/png', 'png', 100, '32x18', 1750200001, 1750200001, 0),
  (2, 6, 'forumcover0002', 'a/b/cafe.png', 'ghost.png', 'image/png', 'png', 100, '32x18', 1750230001, 1750230001, 0);

UPDATE bx_forum_discussions SET thumb = 1 WHERE id = 1;
UPDATE bx_forum_discussions SET thumb = 2 WHERE id = 4;

INSERT INTO bx_forum_photos (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
  (1, 1, 'forumphoto0001', 'a/b/map.png', 'map.png', 'image/png', 'png', 90, '16x16', 1750200010, 1750200010, 0),
  (2, 3, 'forumphoto0002', 'a/b/flour.png', 'flour.png', 'image/png', 'png', 90, '16x16', 1750220010, 1750220010, 0);

INSERT INTO bx_forum_files (id, profile_id, remote_id, path, file_name, mime_type, ext, size, added, modified, private) VALUES
  (1, 1, 'forumfile0001', 'a/b/rota.pdf', 'meeting-points.pdf', 'application/pdf', 'pdf', 125, 1750200020, 1750200020, 0),
  (2, 2, 'forumfile0002', 'a/b/reply-scan.pdf', 'reply-scan.pdf', 'application/pdf', 'pdf', 125, 1750201010, 1750201010, 0);

-- What ties uploads to the posts and discussions they were saved with.
INSERT INTO sys_storage_ghosts (id, profile_id, object, content_id, created, `order`) VALUES
  (1, 1, 'bx_posts_photos', 1, 1750010010, 0),
  (2, 1, 'bx_posts_photos', 1, 1750010020, 0),
  (3, 2, 'bx_posts_photos', 2, 1750020010, 0),
  (4, 66, 'bx_posts_photos', 7, 1750070010, 0),
  (5, 1, 'bx_posts_photos', 0, 1750080010, 0),
  (8, 3, 'bx_posts_photos', 1, 1750010070, 0),
  (9, 3, 'bx_posts_photos', 6, 1750060010, 0),
  (10, 3, 'bx_posts_photos', 4, 1750040010, 0),
  (1, 1, 'bx_posts_videos', 1, 1750010030, 0),
  (1, 1, 'bx_posts_sounds', 1, 1750010040, 0),
  (1, 1, 'bx_posts_files', 1, 1750010050, 0),
  (2, 1, 'bx_posts_files', 1, 1750010060, 0),
  (1, 1, 'bx_posts_covers', 1, 1750010001, 0),
  (1, 1, 'bx_forum_photos', 1, 1750200010, 0),
  (2, 3, 'bx_forum_photos', 3, 1750220010, 0),
  (1, 1, 'bx_forum_files', 1, 1750200020, 0),
  (2, 2, 'bx_forum_files_cmts', 1, 1750201010, 0);

-- Timeline posts. Post 4 has two photos, a video and a PDF; post 9, in the
-- closed group, a photo. Post 20 is a photo and no text; post 21 a video
-- and no text, and the video's file isn't in storage, so nothing of it can
-- be shown. Post 10 isn't imported.
INSERT INTO bx_timeline_photos (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
  (1, 1, 'feedphoto0001', 'a/b/fog-1.png', 'fog-1.png', 'image/png', 'png', 90, '18x12', 1750400001, 1750400001, 0),
  (2, 1, 'feedphoto0002', 'a/b/fog-2.png', 'fog-2.png', 'image/png', 'png', 90, '18x12', 1750400002, 1750400002, 0),
  (3, 2, 'feedphoto0003', 'a/b/dough.png', 'dough.png', 'image/png', 'png', 90, '12x18', 1750450001, 1750450001, 0),
  (4, 1, 'feedphoto0004', 'a/b/shells.png', 'shells.png', 'image/png', 'png', 90, '15x15', 1750510001, 1750510001, 0),
  (5, 6, 'feedphoto0005', 'a/b/shells.png', 'ghost.png', 'image/png', 'png', 90, '15x15', 1750460001, 1750460001, 0);

INSERT INTO bx_timeline_photos2events (id, event_id, media_id) VALUES
  (1, 4, 1),
  (2, 4, 2),
  (3, 9, 3),
  (4, 20, 4),
  (5, 10, 5);

INSERT INTO bx_timeline_videos (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
  (1, 1, 'feedvideo0001', 'a/b/tide.mp4', 'tide.mp4', 'video/mp4', 'mp4', 1858, '64x48', 1750400003, 1750400003, 0),
  (2, 3, 'feedvideo0002', 'a/b/swell.mp4', 'swell.mp4', 'video/mp4', 'mp4', 1000, '640x360', 1750515001, 1750515001, 0);

INSERT INTO bx_timeline_videos2events (id, event_id, media_id) VALUES
  (1, 4, 1),
  (2, 21, 2);

INSERT INTO bx_timeline_files (id, profile_id, remote_id, path, file_name, mime_type, ext, size, added, modified, private) VALUES
  (1, 1, 'feedfile0001', 'a/b/fog-report.pdf', 'fog-report.pdf', 'application/pdf', 'pdf', 125, 1750400004, 1750400004, 0);

INSERT INTO bx_timeline_files2events (id, event_id, media_id) VALUES
  (1, 4, 1);

-- Pictures uploaded in UNA's editor, which writes each into the text as a
-- link to its image transcoder with the file's id (`h`) and a signature
-- UNA checks. una-rs's text has no pictures, so they become attachments,
-- each of an item of the member who uploaded it:
--   1 Ada's, in her post 1 (with a photo of the post itself, which is an
--     attachment already, and a picture from another site, which is left
--     out) and again in her timeline post 4: a file is one item's;
--   2 Brook's, in his discussion 2, by the stored file's own address;
--   3 Cyrus's, in his timeline post 22;
--   4 uploaded as Quill & Co, Ada's organization, in Ada's discussion 1:
--     two profiles of one account are one member;
--   5 Brook's, in his post 9, which only his friends see. Cyrus's public
--     post 22 names it too, by its id and without a signature, as anyone
--     can write: it isn't his, and isn't brought for him.
INSERT INTO sys_images_editor (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
  (1, 1, 'editorimg0001', 'a/b/sketch.png', 'sketch.png', 'image/png', 'png', 90, '24x16', 1750010100, 1750010100, 0),
  (2, 2, 'editorimg0002', 'a/b/chalkboard.png', 'chalkboard.png', 'image/png', 'png', 90, '24x16', 1750210100, 1750210100, 0),
  (3, 3, 'editorimg0003', 'a/b/knot.png', 'knot.png', 'image/png', 'png', 90, '16x24', 1750520000, 1750520000, 0),
  (4, 7, 'editorimg0004', 'a/b/sketch.png', 'compass.png', 'image/png', 'png', 90, '24x16', 1750200100, 1750200100, 0),
  (5, 2, 'editorimg0005', 'a/b/knot.png', 'kitchen-plan.png', 'image/png', 'png', 90, '16x24', 1750090100, 1750090100, 0);

UPDATE bx_posts_posts SET text = CONCAT(text,
  '<p><img src="https://una.example.test/image_transcoder.php?o=sys_images_editor&amp;h=1&amp;dpx=2&amp;t=1750010100&amp;s=5f0c"></p>',
  '<p><img src="https://una.example.test/s/bx_posts_photos/postphoto0001.png"><img src="https://elsewhere.example.test/cat.gif"></p>')
  WHERE id = 1;
UPDATE bx_posts_posts SET text = CONCAT(text, '<p><img alt="plan > sketch" src="https://una.example.test/image_transcoder.php?o=sys_images_editor&amp;h=5&amp;dpx=1&amp;t=1750090100&amp;s=c41d"></p>') WHERE id = 9;
UPDATE bx_forum_discussions SET text = CONCAT(text, '<p><img src="https://una.example.test/image_transcoder.php?o=sys_images_editor&amp;h=4&amp;dpx=1&amp;t=1750200100&amp;s=0b7e"></p>') WHERE id = 1;
UPDATE bx_forum_discussions SET text = CONCAT(text, '<p><img src="https://una.example.test/s/sys_images_editor/editorimg0002.png"></p>') WHERE id = 2;
UPDATE bx_timeline_events SET content = 'a:1:{s:4:"text";s:152:"Morning fog over the harbour.<img src="https://una.example.test/image_transcoder.php?o=sys_images_editor&amp;h=1&amp;dpx=1&amp;t=1750400000&amp;s=5f0c">";}' WHERE id = 4;

INSERT INTO bx_timeline_events (id, owner_id, `system`, type, action, object_id, object_owner_id, object_privacy_view, content, title, description, date, published, reacted, status, status_admin, pinned, sticked, promoted) VALUES
  (20, 1, 0, 'timeline_common_post', '', 1, 1, '3', 'a:1:{s:4:"text";s:0:"";}', '', '{profile_name} added a post', 1750510000, 1750510000, 1750510000, 'active', 'active', 0, 0, 0),
  (21, 3, 0, 'timeline_common_post', '', 3, 3, '3', 'a:1:{s:4:"text";s:0:"";}', '', '{profile_name} added a post', 1750515000, 1750515000, 1750515000, 'active', 'active', 0, 0, 0),
  (22, 3, 0, 'timeline_common_post', '', 3, 3, '3', 'a:1:{s:4:"text";s:261:"<p>Low tide at six.</p><img src="https://una.example.test/image_transcoder.php?o=sys_images_editor&amp;h=3&amp;dpx=1&amp;t=1750520000&amp;s=9a1e"><img src="https://una.example.test/image_transcoder.php?o=sys_images_editor&amp;h=5@2x&amp;dpx=2&amp;t=1750520000">";}', 'Low tide at six.', '{profile_name} added a post', 1750520000, 1750520000, 1750520000, 'active', 'active', 0, 0, 0);

-- Profile fields: the person and organization forms as UNA's install
-- makes them (a few of their own inputs, the standard fields), plus the
-- site's own fields from Studio (`module = 'custom'`), their pre-lists,
-- captions in English and Russian (and one in German, a language switched
-- off, which is left out), displays,
-- owners' privacy choices and values.

INSERT INTO sys_localization_keys (ID, IDCategory, `Key`) VALUES
  (6, 0, '_Male'),
  (7, 0, '_Female'),
  (8, 0, '__New Zealand'),
  (9, 0, '__Portugal'),
  (10, 0, '_bx_orgs_cat_Agriculture'),
  (11, 0, '_bx_orgs_cat_Financial'),
  (12, 0, '_custom_hobby_hiking'),
  (13, 0, '_custom_hobby_sailing'),
  (14, 0, '_custom_hobby_chess'),
  (15, 0, '_custom_hobby_knots'),
  (16, 0, '_bx_persons_form_profile_input_gender'),
  (17, 0, '_bx_persons_form_profile_input_birthday'),
  (18, 0, '_bx_persons_form_profile_input_last_name'),
  (19, 0, '_custom_input_hobbies'),
  (20, 0, '_custom_input_hobbies_info'),
  (21, 0, '_custom_input_sailing_since'),
  (22, 0, '_custom_input_home_country'),
  (23, 0, '_custom_input_favorite_hobby'),
  (24, 0, '_custom_input_motto'),
  (25, 0, '_custom_input_boat_length'),
  (26, 0, '_custom_input_staff_notes'),
  (27, 0, '_custom_input_story'),
  (28, 0, '_bx_orgs_form_profile_input_org_cat'),
  (29, 0, '_bx_orgs_form_profile_input_join_confirm'),
  (30, 0, '_custom_input_founded'),
  (31, 0, '_custom_input_website'),
  (32, 0, '_custom_input_fleet_size'),
  (33, 0, '_custom_input_newsletter'),
  (34, 0, '_custom_input_org_motto'),
  (35, 0, '_custom_input_club_rank'),
  (36, 0, '_custom_input_sail_number'),
  (37, 0, '_custom_input_last_regatta'),
  (38, 0, '_custom_input_wind_range'),
  (39, 0, '_custom_input_dues'),
  (40, 0, '_custom_input_joined_club');

INSERT INTO sys_localization_strings (IDKey, IDLanguage, `String`) VALUES
  (6, 1, 'Man'), (6, 2, 'Мужчина'),
  (7, 1, 'Woman'), (7, 2, 'Женщина'),
  (8, 1, 'New Zealand'), (8, 2, 'Новая Зеландия'),
  (9, 1, 'Portugal'), (9, 2, 'Португалия'),
  (10, 1, 'Agriculture'), (10, 2, 'Сельское хозяйство'),
  (11, 1, 'Financial'), (11, 2, 'Финансы'),
  (12, 1, 'Hiking'), (12, 2, 'Походы'),
  (13, 1, 'Sailing'), (13, 2, 'Парусный спорт'),
  (14, 1, 'Chess'), (14, 2, 'Шахматы'),
  (15, 1, 'Knots'), (15, 2, 'Узлы'),
  (16, 1, 'Gender'), (16, 2, 'Пол'),
  (17, 1, 'Birthday'), (17, 2, 'День рождения'),
  (18, 1, 'Last Name'), (18, 2, 'Фамилия'),
  (19, 1, 'Hobbies'), (19, 2, 'Увлечения'), (19, 3, 'Hobbys'),
  (20, 1, 'Pick any.'), (20, 2, 'Выберите любые.'),
  (21, 1, 'Sailing since'), (21, 2, 'Под парусом с'),
  (22, 1, 'Home country'), (22, 2, 'Страна'),
  (23, 1, 'Favourite hobby'), (23, 2, 'Любимое увлечение'),
  (24, 1, 'Motto'), (24, 2, 'Девиз'),
  (25, 1, 'Boat length (m)'), (25, 2, 'Длина лодки (м)'),
  (26, 1, 'Staff notes'), (26, 2, 'Заметки модераторов'),
  (27, 1, 'Story'), (27, 2, 'История'),
  (28, 1, 'Category'), (28, 2, 'Категория'),
  (29, 1, 'Approval required to join'), (29, 2, 'Вступление по одобрению'),
  (30, 1, 'Founded'), (30, 2, 'Основана'),
  (31, 1, 'Website'), (31, 2, 'Сайт'),
  (32, 1, 'Fleet size'), (32, 2, 'Размер флота'),
  (33, 1, 'Sends a newsletter'), (33, 2, 'Рассылка'),
  (34, 1, 'Company motto'), (34, 2, 'Девиз компании'),
  (35, 1, 'Club rank'), (35, 2, 'Звание в клубе'),
  (36, 1, 'Sail number'), (36, 2, 'Номер на парусе'),
  (37, 1, 'Last regatta'), (37, 2, 'Последняя регата'),
  (38, 1, 'Wind range (knots)'), (38, 2, 'Ветер (узлы)'),
  (39, 1, 'Club dues'), (39, 2, 'Взносы'),
  (40, 1, 'Joined the club'), (40, 2, 'В клубе с');

-- `Hull Types` is a key una-rs can't hold (a space), so the list and the
-- field drawing from it are skipped.
INSERT INTO sys_form_pre_lists (id, module, `key`, title, use_for_sets, extendable) VALUES
  (1, 'system', 'Sex', '_adm_form_txt_pre_lists_sex', 1, 1),
  (2, 'system', 'Country', '_adm_form_txt_pre_lists_country', 0, 1),
  (3, 'bx_organizations', 'bx_organizations_cats', '_bx_orgs_pre_lists_cats', 0, 1),
  (4, 'custom', 'Hobbies', '_custom_pre_lists_hobbies', 1, 1),
  (5, 'custom', 'Hull Types', '_custom_pre_lists_hulls', 0, 1);

INSERT INTO sys_form_pre_values (id, `Key`, Value, `Order`, LKey) VALUES
  (7, 'Sex', '', 1, '_sys_not_specified'),
  (8, 'Sex', '1', 2, '_Male'),
  (9, 'Sex', '2', 3, '_Female'),
  (10, 'Country', 'NZ', 1, '__New Zealand'),
  (11, 'Country', 'PT', 2, '__Portugal'),
  (12, 'bx_organizations_cats', '', 0, '_sys_please_select'),
  (13, 'bx_organizations_cats', '1', 1, '_bx_orgs_cat_Agriculture'),
  (14, 'bx_organizations_cats', '2', 2, '_bx_orgs_cat_Financial'),
  (15, 'Hobbies', '1', 1, '_custom_hobby_hiking'),
  (16, 'Hobbies', '2', 2, '_custom_hobby_sailing'),
  (17, 'Hobbies', '3', 3, '_custom_hobby_chess'),
  (18, 'Hobbies', '4', 4, '_custom_hobby_knots'),
  (19, 'Hull Types', '1', 1, '_custom_hull_mono');

-- Inputs 1 to 6 and 30, 33 are the modules' own, kept elsewhere or not
-- needed; 7 to 9, 31 and 32 are the standard fields. Of the site's own,
-- 17 to 19 have no una-rs type, 20 is a header and 21 draws from the list
-- una-rs can't hold. Hobbies (a set) and the fleet size let their owners
-- choose who sees them; staff notes are shown to moderators and
-- administrators only (levels 7 and 8, mask 192), and the club rank is
-- edited by them only; the website and sail number are unique. The
-- organization's motto has the name of a person's field.
-- A last regatta is a date and time stored as a timestamp, the wind range a
-- double range, dues a price, and joining the club a `DateUtc` date.
INSERT INTO sys_form_inputs (id, object, module, name, `values`, type, caption_system, caption, info, required, `unique`, html, privacy, checker_func, checker_params, db_pass) VALUES
  (1, 'bx_person', 'bx_persons', 'allow_view_to', '', 'custom', '_bx_persons_form_profile_input_sys_allow_view_to', '', '', 0, 0, 0, 0, '', '', ''),
  (2, 'bx_person', 'bx_persons', 'fullname', '', 'text', '', '_bx_persons_form_profile_input_fullname', '', 1, 0, 0, 0, 'ProfileName', '', 'Xss'),
  (3, 'bx_person', 'bx_persons', 'description', '', 'textarea', '', '_bx_persons_form_profile_input_desc', '', 0, 0, 1, 0, '', '', 'XssHtml'),
  (4, 'bx_person', 'bx_persons', 'picture', '', 'files', '', '_bx_persons_form_profile_input_picture', '', 0, 0, 0, 0, '', '', ''),
  (5, 'bx_person', 'bx_persons', 'location', '', 'location', '', '_sys_form_input_location', '', 0, 0, 0, 0, '', '', ''),
  (6, 'bx_person', 'bx_persons', 'do_submit', '', 'submit', '', '', '', 0, 0, 0, 0, '', '', ''),
  (7, 'bx_person', 'bx_persons', 'gender', '#!Sex', 'select', '', '_bx_persons_form_profile_input_gender', '', 0, 0, 0, 0, '', '', 'Xss'),
  (8, 'bx_person', 'bx_persons', 'birthday', '', 'datepicker', '', '_bx_persons_form_profile_input_birthday', '', 1, 0, 0, 0, 'date_range', 'a:3:{s:3:"min";i:18;s:3:"max";i:99;s:8:"required";b:0;}', 'Date'),
  (9, 'bx_person', 'bx_persons', 'last_name', '', 'text', '', '_bx_persons_form_profile_input_last_name', '', 1, 0, 0, 0, '', '', 'Xss'),
  (10, 'bx_person', 'custom', 'hobbies', '#!Hobbies', 'checkbox_set', '', '_custom_input_hobbies', '_custom_input_hobbies_info', 0, 0, 0, 1, '', '', 'Set'),
  (11, 'bx_person', 'custom', 'sailing_since', '', 'datepicker', '', '_custom_input_sailing_since', '', 0, 0, 0, 0, '', '', 'DateTs'),
  (12, 'bx_person', 'custom', 'home_country', '#!Country', 'select', '', '_custom_input_home_country', '', 0, 0, 0, 0, '', '', 'Xss'),
  (13, 'bx_person', 'custom', 'favorite_hobby', '#!Hobbies', 'select', '', '_custom_input_favorite_hobby', '', 0, 0, 0, 0, '', '', 'Xss'),
  (14, 'bx_person', 'custom', 'motto', '', 'text', '', '_custom_input_motto', '', 0, 0, 0, 0, 'length', 'a:2:{s:3:"min";i:2;s:3:"max";i:60;}', 'Xss'),
  (15, 'bx_person', 'custom', 'boat_length', '', 'number', '', '_custom_input_boat_length', '', 0, 0, 0, 0, '', '', 'Int'),
  (16, 'bx_person', 'custom', 'staff_notes', '', 'textarea', '', '_custom_input_staff_notes', '', 0, 0, 0, 0, '', '', 'XssMultiline'),
  (17, 'bx_person', 'custom', 'home_port', '', 'location', '', '_custom_input_home_port', '', 0, 0, 0, 0, '', '', ''),
  (18, 'bx_person', 'custom', 'logbook', '', 'files', '', '_custom_input_logbook', '', 0, 0, 0, 0, '', '', ''),
  (19, 'bx_person', 'custom', 'crew', 'bx_person_crew', 'nested_form', '', '_custom_input_crew', '', 0, 0, 0, 0, '', '', ''),
  (20, 'bx_person', 'custom', 'about_boat', '', 'block_header', '', '_custom_input_about_boat', '', 0, 0, 0, 0, '', '', ''),
  (21, 'bx_person', 'custom', 'hull', '#!Hull Types', 'select', '', '_custom_input_hull', '', 0, 0, 0, 0, '', '', 'Xss'),
  (22, 'bx_person', 'custom', 'story', '', 'textarea', '', '_custom_input_story', '', 0, 0, 2, 0, '', '', 'XssHtml'),
  (30, 'bx_organization', 'bx_organizations', 'org_name', '', 'text', '', '_bx_orgs_form_profile_input_org_name', '', 1, 0, 0, 0, 'ProfileName', '', 'Xss'),
  (31, 'bx_organization', 'bx_organizations', 'org_cat', '#!bx_organizations_cats', 'select', '', '_bx_orgs_form_profile_input_org_cat', '', 1, 0, 0, 0, 'avail', '', 'Xss'),
  (32, 'bx_organization', 'bx_organizations', 'join_confirmation', '', 'switcher', '', '_bx_orgs_form_profile_input_join_confirm', '', 0, 0, 0, 0, '', '', 'Xss'),
  (33, 'bx_organization', 'bx_organizations', 'location', '', 'location', '', '_sys_form_input_location', '', 0, 0, 0, 0, '', '', ''),
  (34, 'bx_organization', 'custom', 'founded', '', 'datepicker', '', '_custom_input_founded', '', 0, 0, 0, 0, '', '', 'Date'),
  (35, 'bx_organization', 'custom', 'website', '', 'text', '', '_custom_input_website', '', 0, 1, 0, 0, '', '', 'Xss'),
  (36, 'bx_organization', 'custom', 'fleet_size', '', 'number', '', '_custom_input_fleet_size', '', 0, 0, 0, 1, '', '', 'Int'),
  (37, 'bx_organization', 'custom', 'newsletter', '', 'checkbox', '', '_custom_input_newsletter', '', 0, 0, 0, 0, '', '', 'Int'),
  (38, 'bx_organization', 'custom', 'motto', '', 'text', '', '_custom_input_org_motto', '', 0, 0, 0, 0, '', '', 'Xss'),
  (23, 'bx_person', 'custom', 'club_rank', '', 'text', '', '_custom_input_club_rank', '', 0, 0, 0, 0, '', '', 'Xss'),
  (24, 'bx_person', 'custom', 'sail_number', '', 'text', '', '_custom_input_sail_number', '', 0, 1, 0, 0, '', '', 'Xss'),
  (25, 'bx_person', 'custom', 'last_regatta', '', 'datetime', '', '_custom_input_last_regatta', '', 0, 0, 0, 0, '', '', 'DateTimeTs'),
  (26, 'bx_person', 'custom', 'wind_range', '', 'doublerange', '', '_custom_input_wind_range', '', 0, 0, 0, 0, '', '', 'Xss'),
  (27, 'bx_person', 'custom', 'dues', '', 'price', '', '_custom_input_dues', '', 0, 0, 0, 0, '', '', 'Float'),
  (28, 'bx_person', 'custom', 'joined_club', '', 'datepicker', '', '_custom_input_joined_club', '', 0, 0, 0, 0, '', '', 'DateUtc');

INSERT INTO sys_form_display_inputs (display_name, input_name, visible_for_levels, active, `order`) VALUES
  ('bx_person_add', 'picture', 2147483647, 1, 1),
  ('bx_person_add', 'gender', 2147483647, 1, 2),
  ('bx_person_add', 'birthday', 2147483647, 1, 3),
  ('bx_person_add', 'fullname', 2147483647, 1, 4),
  ('bx_person_add', 'last_name', 2147483647, 0, 5),
  ('bx_person_add', 'hobbies', 2147483647, 1, 10),
  ('bx_person_add', 'home_country', 2147483647, 1, 12),
  ('bx_person_add', 'motto', 2147483647, 1, 14),
  ('bx_person_add', 'do_submit', 2147483647, 1, 30),
  ('bx_person_edit', 'gender', 2147483647, 1, 2),
  ('bx_person_edit', 'birthday', 2147483647, 1, 3),
  ('bx_person_edit', 'last_name', 2147483647, 0, 5),
  ('bx_person_edit', 'hobbies', 2147483647, 1, 10),
  ('bx_person_edit', 'sailing_since', 2147483647, 1, 11),
  ('bx_person_edit', 'home_country', 2147483647, 1, 12),
  ('bx_person_edit', 'favorite_hobby', 2147483647, 1, 13),
  ('bx_person_edit', 'motto', 2147483647, 1, 14),
  ('bx_person_edit', 'boat_length', 2147483647, 1, 15),
  ('bx_person_edit', 'staff_notes', 2147483647, 1, 16),
  ('bx_person_edit', 'story', 2147483647, 1, 17),
  ('bx_person_view', 'gender', 2147483647, 1, 1),
  ('bx_person_view', 'birthday', 2147483647, 1, 2),
  ('bx_person_view', 'last_name', 2147483647, 0, 4),
  ('bx_person_view', 'hobbies', 2147483647, 1, 10),
  ('bx_person_view', 'sailing_since', 2147483647, 1, 11),
  ('bx_person_view', 'home_country', 2147483647, 1, 12),
  ('bx_person_view', 'favorite_hobby', 2147483647, 1, 13),
  ('bx_person_view', 'motto', 2147483647, 1, 14),
  ('bx_person_view', 'boat_length', 2147483647, 1, 15),
  ('bx_person_view', 'staff_notes', 192, 1, 16),
  ('bx_person_view_full', 'staff_notes', 192, 1, 16),
  ('bx_person_view_full', 'story', 2147483647, 1, 17),
  ('bx_organization_add', 'org_name', 2147483647, 1, 3),
  ('bx_organization_add', 'org_cat', 2147483647, 1, 4),
  ('bx_organization_add', 'join_confirmation', 2147483647, 1, 7),
  ('bx_organization_add', 'website', 2147483647, 1, 8),
  ('bx_organization_edit', 'org_cat', 2147483647, 1, 3),
  ('bx_organization_edit', 'join_confirmation', 2147483647, 1, 6),
  ('bx_organization_edit', 'founded', 2147483647, 1, 7),
  ('bx_organization_edit', 'website', 2147483647, 1, 8),
  ('bx_organization_edit', 'fleet_size', 2147483647, 1, 9),
  ('bx_organization_edit', 'newsletter', 2147483647, 1, 10),
  ('bx_organization_view', 'org_cat', 2147483647, 1, 2),
  ('bx_organization_view', 'founded', 2147483647, 1, 7),
  ('bx_organization_view', 'website', 2147483647, 1, 8),
  ('bx_organization_view', 'fleet_size', 2147483647, 1, 9),
  ('bx_organization_edit', 'motto', 2147483647, 1, 11),
  ('bx_organization_view', 'motto', 2147483647, 1, 11),
  ('bx_person_edit', 'club_rank', 192, 1, 18),
  ('bx_person_view', 'club_rank', 2147483647, 1, 18),
  ('bx_person_edit', 'sail_number', 2147483647, 1, 19),
  ('bx_person_view', 'sail_number', 2147483647, 1, 19),
  ('bx_person_edit', 'last_regatta', 2147483647, 1, 20),
  ('bx_person_view', 'last_regatta', 2147483647, 1, 20),
  ('bx_person_edit', 'wind_range', 2147483647, 1, 21),
  ('bx_person_view', 'wind_range', 2147483647, 1, 21),
  ('bx_person_edit', 'dues', 2147483647, 1, 22),
  ('bx_person_view', 'dues', 2147483647, 1, 22),
  ('bx_person_edit', 'joined_club', 2147483647, 1, 23),
  ('bx_person_view', 'joined_club', 2147483647, 1, 23);

-- Values. Ada: a set of two hobbies (bits 1 and 2) she shows to friends,
-- sailing since 1 June 2015 as a timestamp, and the rest. Brook, whose
-- profile only friends see: two hobbies he shows to selected friends (6),
-- which una-rs can't express, a favourite hobby the list doesn't have
-- (skipped), and a gender and birthday of fields public to all (skipped,
-- his profile being narrower). Cyrus: a hobby the list has and one it
-- doesn't (bit 6), a sail number Ada already has (case aside, so taken) and
-- a wind range with a negative end. Eli's profile is private: his motto
-- (public to all) is skipped and his hobby, his to choose, private. Flo's
-- birthday is under the birthday's 18 years (skipped). Ghost is never
-- imported.
UPDATE bx_persons_data SET gender = '2', birthday = '1990-04-12', last_name = 'Quill', hobbies = 3,
  sailing_since = 1433116800, home_country = 'NZ', favorite_hobby = '2', motto = 'Fair winds',
  boat_length = 9, staff_notes = 'Paid dues in cash.', story = '<p>Built a <b>dinghy</b>.</p>',
  club_rank = 'Bosun', sail_number = 'NZL 42', last_regatta = 1700000000, wind_range = '12-25',
  dues = 12.5, joined_club = 1582934400
  WHERE id = 1;
UPDATE bx_persons_data SET gender = '1', birthday = '1985-09-30', hobbies = 12, favorite_hobby = '9',
  allow_view_to = '5' WHERE id = 2;
UPDATE bx_persons_data SET motto = 'Steady as she goes', hobbies = 33, sail_number = 'nzl 42',
  wind_range = '-5-10' WHERE id = 3;
UPDATE bx_persons_data SET motto = 'Quiet waters', hobbies = 1, allow_view_to = '2' WHERE id = 5;
UPDATE bx_persons_data SET motto = 'Boo' WHERE id = 6;
UPDATE bx_persons_data SET birthday = '2016-01-01' WHERE id = 7;
UPDATE bx_organizations_data SET org_cat = 2, join_confirmation = 1, founded = '2001-03-15',
  website = 'https://quill.example', fleet_size = 4, newsletter = 1, motto = 'Charts for all' WHERE id = 1;

-- The owners' choices: Ada's hobbies for friends, Brook's for selected
-- friends, the organization's fleet size for members.
INSERT INTO sys_form_inputs_privacy (input_id, author_id, allow_view_to) VALUES
  (10, 1, '5'),
  (10, 2, '6'),
  (36, 7, '4');

-- Notification settings. Handlers as UNA's modules register them (an
-- alert's unit and action); each has a setting per type and delivery,
-- numbered here in the order site, email, push:
--
--   handler                                      type            settings
--    2 meta_mention / added                      personal         1-3
--    3 sys_profiles_friends / connection_added   personal         4-6
--    4 sys_profiles_subscriptions / connection_added personal     7-9
--    5 comment / added                           personal        10-12
--    6 bx_posts / added                          follow_member   13-15
--                                                follow_context  16-18
--    7 bx_posts / commentPost                    personal        19-21
--                                                follow_member   22-24
--                                                follow_context  25-27
--    8 bx_posts / replyPost                      personal        28-30
--    9 bx_posts / doVote                         personal        31-33
--                                                follow_member   34-36
--   10 bx_posts_reactions / doVote               personal        37-39
--   11 bx_timeline / commentPost                 personal        40-42
--   12 bx_timeline / repost                      personal        43-45
--   13 bx_messenger / got_jot_ntfs               personal        46-48
--   14 bx_groups / join_request                  follow_member   49-51
--                                                follow_context  52-54
--   15 bx_groups / join_invitation_notif         personal        55-57
--   16 bx_market / added                         follow_member   58-60
--   17 bx_groups / fan_added                     follow_member   61-63
--                                                follow_context  64-66
--
-- una-rs has kinds for the personal ones but 5 ("someone commented where
-- you did"), and for a group's join requests and new members as its
-- followers got them (its admins, and the member who joined); the rest are
-- counted as unmapped: 27 settings. The messenger's site setting has no
-- channel in una-rs, whose messages aren't shown as notifications.
INSERT INTO bx_notifications_handlers (id, `group`, type, alert_unit, alert_action, content) VALUES
  (1, 'profile', 'delete', 'profile', 'delete', ''),
  (2, 'mention', 'insert', 'meta_mention', 'added', ''),
  (3, 'friendship', 'insert', 'sys_profiles_friends', 'connection_added', ''),
  (4, 'subscription', 'insert', 'sys_profiles_subscriptions', 'connection_added', ''),
  (5, 'comment', 'insert', 'comment', 'added', ''),
  (6, 'bx_posts_object', 'insert', 'bx_posts', 'added', ''),
  (7, 'bx_posts_comment', 'insert', 'bx_posts', 'commentPost', ''),
  (8, 'bx_posts_reply', 'insert', 'bx_posts', 'replyPost', ''),
  (9, 'bx_posts_vote', 'insert', 'bx_posts', 'doVote', ''),
  (10, 'bx_posts_reaction', 'insert', 'bx_posts_reactions', 'doVote', ''),
  (11, 'bx_timeline_comment', 'insert', 'bx_timeline', 'commentPost', ''),
  (12, 'bx_timeline_repost', 'insert', 'bx_timeline', 'repost', ''),
  (13, 'bx_messenger', 'insert', 'bx_messenger', 'got_jot_ntfs', ''),
  (14, 'bx_groups_join_request', 'insert', 'bx_groups', 'join_request', ''),
  (15, 'bx_groups_join_invitation', 'insert', 'bx_groups', 'join_invitation_notif', ''),
  (16, 'bx_market_object', 'insert', 'bx_market', 'added', ''),
  (17, 'bx_groups_fan_added', 'insert', 'bx_groups', 'fan_added', '');

INSERT INTO bx_notifications_settings (id, `group`, handler_id, delivery, type, value, active) VALUES
  (1, 'mention', 2, 'site', 'personal', 1, 1),
  -- The admin switched emails about mentions off for everyone.
  (2, 'mention', 2, 'email', 'personal', 1, 0),
  (3, 'mention', 2, 'push', 'personal', 1, 1),
  (4, 'friendship', 3, 'site', 'personal', 1, 1),
  (5, 'friendship', 3, 'email', 'personal', 1, 1),
  (6, 'friendship', 3, 'push', 'personal', 1, 1),
  (7, 'subscription', 4, 'site', 'personal', 1, 1),
  (8, 'subscription', 4, 'email', 'personal', 1, 1),
  (9, 'subscription', 4, 'push', 'personal', 1, 1),
  (10, 'comment', 5, 'site', 'personal', 1, 1),
  (11, 'comment', 5, 'email', 'personal', 1, 1),
  (12, 'comment', 5, 'push', 'personal', 1, 1),
  (13, 'content', 6, 'site', 'follow_member', 1, 1),
  (14, 'content', 6, 'email', 'follow_member', 1, 1),
  (15, 'content', 6, 'push', 'follow_member', 1, 1),
  (16, 'content', 6, 'site', 'follow_context', 1, 1),
  (17, 'content', 6, 'email', 'follow_context', 1, 1),
  (18, 'content', 6, 'push', 'follow_context', 1, 1),
  -- The admin switched comments on posts off in the app for everyone. With
  -- setting 40 below, which is allowed and off by default, the app shows no
  -- comments by default in una-rs either: one setting's switch doesn't
  -- stand in for the other's answer.
  (19, 'comment', 7, 'site', 'personal', 1, 0),
  (20, 'comment', 7, 'email', 'personal', 1, 1),
  (21, 'comment', 7, 'push', 'personal', 1, 1),
  (22, 'comment', 7, 'site', 'follow_member', 1, 1),
  (23, 'comment', 7, 'email', 'follow_member', 1, 1),
  (24, 'comment', 7, 'push', 'follow_member', 1, 1),
  (25, 'comment', 7, 'site', 'follow_context', 1, 1),
  (26, 'comment', 7, 'email', 'follow_context', 1, 1),
  (27, 'comment', 7, 'push', 'follow_context', 1, 1),
  (28, 'reply', 8, 'site', 'personal', 1, 1),
  (29, 'reply', 8, 'email', 'personal', 1, 1),
  (30, 'reply', 8, 'push', 'personal', 1, 1),
  (31, 'vote', 9, 'site', 'personal', 1, 1),
  (32, 'vote', 9, 'email', 'personal', 1, 1),
  (33, 'vote', 9, 'push', 'personal', 1, 1),
  (34, 'vote', 9, 'site', 'follow_member', 1, 1),
  (35, 'vote', 9, 'email', 'follow_member', 1, 1),
  (36, 'vote', 9, 'push', 'follow_member', 1, 1),
  (37, 'vote', 10, 'site', 'personal', 1, 1),
  (38, 'vote', 10, 'email', 'personal', 1, 1),
  -- Push about reactions is switched off for everyone, about likes not:
  -- one kind in una-rs, whose push is then switched off.
  (39, 'vote', 10, 'push', 'personal', 1, 0),
  -- Comments on timeline posts are off by default in the app and by email,
  -- comments on posts on: one kind in una-rs, where email takes the "off"
  -- and the app the "on".
  (40, 'comment', 11, 'site', 'personal', 0, 1),
  (41, 'comment', 11, 'email', 'personal', 0, 1),
  (42, 'comment', 11, 'push', 'personal', 1, 1),
  (43, 'content', 12, 'site', 'personal', 1, 1),
  (44, 'content', 12, 'email', 'personal', 1, 1),
  -- The admin changed a default: no push about reposts unless a member
  -- asks for it.
  (45, 'content', 12, 'push', 'personal', 0, 1),
  (46, 'bx_messenger', 13, 'site', 'personal', 1, 1),
  (47, 'bx_messenger', 13, 'email', 'personal', 1, 1),
  (48, 'bx_messenger', 13, 'push', 'personal', 1, 1),
  (49, 'join', 14, 'site', 'follow_member', 1, 1),
  (50, 'join', 14, 'email', 'follow_member', 1, 1),
  (51, 'join', 14, 'push', 'follow_member', 1, 1),
  (52, 'join', 14, 'site', 'follow_context', 1, 1),
  (53, 'join', 14, 'email', 'follow_context', 1, 1),
  (54, 'join', 14, 'push', 'follow_context', 1, 1),
  (55, 'invite', 15, 'site', 'personal', 1, 1),
  (56, 'invite', 15, 'email', 'personal', 1, 1),
  (57, 'invite', 15, 'push', 'personal', 1, 1),
  (58, 'content', 16, 'site', 'follow_member', 1, 1),
  (59, 'content', 16, 'email', 'follow_member', 1, 1),
  (60, 'content', 16, 'push', 'follow_member', 1, 1),
  (61, 'fan', 17, 'site', 'follow_member', 1, 1),
  (62, 'fan', 17, 'email', 'follow_member', 1, 1),
  (63, 'fan', 17, 'push', 'follow_member', 1, 1),
  (64, 'fan', 17, 'site', 'follow_context', 1, 1),
  -- No email about new members of a group one follows unless asked for:
  -- una-rs's "your request to join was approved".
  (65, 'fan', 17, 'email', 'follow_context', 0, 1),
  (66, 'fan', 17, 'push', 'follow_context', 1, 1);

-- "Events to hide" in the module's settings: friendship (handler 3) never
-- goes out by push, which is two kinds in una-rs.
INSERT INTO sys_options (id, name, value, type, extra, `check`, check_params) VALUES
  (1, 'bx_notifications_events_hide_site', '', 'rlist', '', '', ''),
  (2, 'bx_notifications_events_hide_email', '', 'rlist', '', '', ''),
  (3, 'bx_notifications_events_hide_push', '3', 'rlist', '', '', ''),
  -- The site's default language, by its name. The importer doesn't set
  -- una-rs's; its report says that they differ.
  (4, 'lang_default', 'ru', 'select', '', '', ''),
  -- A level counts for accounts confirmed by email or phone: Cyrus
  -- confirmed his phone alone.
  (5, 'sys_account_confirmation_type', 'email_or_phone', 'select', '', '', '');

-- Members' own answers (`active` is theirs here; `user_id` is a profile).
-- UNA's settings page writes a row per setting, with its default, for
-- whoever opens it.
INSERT INTO bx_notifications_settings2users (id, user_id, setting_id, active) VALUES
  -- Ada: no email about new followers.
  (1, 1, 8, 0),
  -- Ada: no email about likes of her posts, email about reactions to them;
  -- one kind in una-rs, so no email. In the app likes are off and reactions
  -- on (the default): on, which needs no row.
  (2, 1, 32, 0),
  (3, 1, 38, 1),
  (4, 1, 31, 0),
  -- Ada: a setting una-rs has no kind for.
  (5, 1, 14, 0),
  -- Ghost isn't imported.
  (6, 6, 8, 0),
  -- Cyrus: email about comments on his posts and on his timeline posts,
  -- which the site has off by default.
  (7, 3, 20, 1),
  (8, 3, 41, 1),
  -- Brook: the messenger's site setting has no channel in una-rs; and push
  -- about reposts, off by default.
  (9, 2, 46, 0),
  (10, 2, 45, 1),
  -- A choice about a setting UNA no longer has.
  (11, 1, 999, 0),
  -- Eli: no email about mentions, which the admin switched off anyway.
  (12, 5, 2, 0),
  -- Cyrus: comments on his timeline posts in the app, off by default. On
  -- posts they are switched off for everyone, so that is all he sees.
  (13, 3, 40, 1),
  -- Dana opened the settings page once, which wrote her a row per setting
  -- she saw with its default: comments on posts in the app (switched off
  -- since) and by email, and email about followers. With no row for
  -- comments on timeline posts, off by default, she gets comments neither
  -- in the app nor by email; her "on" for followers is the default's, not
  -- a choice.
  (14, 4, 19, 1),
  (15, 4, 20, 1),
  (16, 4, 8, 1),
  -- Eli: no email about comments on timeline posts, as the default has it.
  (17, 5, 41, 0);

-- The account's switches: Brook takes no notification emails, Ada takes
-- the site's news.
UPDATE sys_accounts SET receive_updates = 0 WHERE id = 2;
UPDATE sys_accounts SET receive_news = 1 WHERE id = 1;
UPDATE sys_accounts SET phone_confirmed = 1 WHERE id = 3;

-- Email templates. Studio files the strings it saves under `Custom`: the
-- welcome email's body was edited there, the forgotten password's wasn't.
-- And one template of the notifications module's own.
INSERT INTO sys_localization_categories (ID, Name) VALUES
  (1, 'System'),
  (2, 'Custom');

INSERT INTO sys_localization_keys (ID, IDCategory, `Key`) VALUES
  (41, 1, '_sys_et_txt_subject_welcome'),
  (42, 2, '_sys_et_txt_body_welcome'),
  (43, 1, '_sys_et_txt_subject_forgot'),
  (44, 1, '_sys_et_txt_body_forgot');

INSERT INTO sys_localization_strings (IDKey, IDLanguage, `String`) VALUES
  (42, 1, '<p>Welcome aboard, {account_name}. The harbour office opens at nine.</p>');

INSERT INTO sys_email_templates (ID, Module, NameSystem, Name, Subject, Body) VALUES
  (1, 'system', '_sys_et_txt_name_system_welcome', 't_Welcome', '_sys_et_txt_subject_welcome', '_sys_et_txt_body_welcome'),
  (2, 'system', '_sys_et_txt_name_system_forgot', 't_Forgot', '_sys_et_txt_subject_forgot', '_sys_et_txt_body_forgot');

INSERT INTO bx_notifications_etemplates (id, type, action, subject, body, active) VALUES
  (1, 'bx_posts', 'commentPost', 'A comment on your post', '<p>{content}</p>', 1);

-- What members did to content and to each other.
--
-- Comments on timeline events. Comments 1 to 3 are on Ada's timeline post
-- 4 (the second a reply; the third a moderator holds back, below), 4 on
-- Brook's post in the closed group, and 5 on the event of post 1, which is
-- that post's: UNA keeps a module item's comments in the timeline's table
-- when the module's own are switched off. Skipped: 6 is on a repost, 7 on
-- the event of a module una-rs doesn't have, 8 by the profile that wasn't
-- imported, 9 on a timeline post that wasn't.
INSERT INTO bx_timeline_comments (cmt_id, cmt_parent_id, cmt_object_id, cmt_author_id, cmt_level, cmt_text, cmt_time, cmt_replies, cmt_pinned) VALUES
  (1, 0, 4, 2, 0, 'Could barely see the pier.', 1750401000, 1, 0),
  (2, 1, 4, 1, 1, 'It lifted by nine.', 1750401100, 0, 0),
  (3, 0, 4, 3, 0, 'Cheap watches, ask me.', 1750401200, 0, 0),
  (4, 0, 9, 1, 0, 'Shaping at five.', 1750451000, 0, 0),
  (5, 0, 1, 3, 0, 'Seen on the timeline.', 1750012500, 0, 0),
  (6, 0, 12, 1, 0, 'On a repost.', 1750481000, 0, 0),
  (7, 0, 14, 2, 0, 'On an event of another module.', 1750501000, 0, 0),
  (8, 0, 4, 6, 0, 'From nobody.', 1750401300, 0, 0),
  (9, 0, 10, 1, 0, 'On a post that never came.', 1750461000, 0, 0);

UPDATE bx_timeline_events SET views = 31 WHERE id = 4;

-- UNA's comment systems, and its ids of comments across them, which the
-- marks on comments name. System 9 is events': its comment 1 is on an
-- event the fixture doesn't have, and stays without a target.
-- Timeline comment 3 waits for a moderator.
INSERT INTO sys_objects_cmts (ID, Name, Module, `Table`) VALUES
  (1, 'bx_posts', 'bx_posts', 'bx_posts_cmts'),
  (2, 'bx_forum', 'bx_forum', 'bx_forum_cmts'),
  (3, 'bx_timeline', 'bx_timeline', 'bx_timeline_comments'),
  (9, 'bx_events', 'bx_events', 'bx_events_cmts');

INSERT INTO sys_cmts_ids (id, system_id, cmt_id, author_id, status_admin) VALUES
  (1, 1, 1, 2, 'active'),
  (2, 1, 3, 3, 'active'),
  (3, 3, 1, 2, 'active'),
  (4, 3, 3, 3, 'pending'),
  (5, 9, 1, 1, 'active'),
  (6, 2, 1, 2, 'active'),
  (7, 1, 5, 6, 'active');

-- Likes ("votes"), reactions and scores. una-rs holds one reaction of a
-- member on an item, a like being the reaction `like`:
--   post 1: Brook's like gives way to his reaction (above), Ada likes it;
--     Brook and Cyrus vote it up and Dana down;
--   timeline post 4: Brook loves it and liked it too (the reaction
--     stands); Cyrus reacted twice, the later one stands; Dana likes it;
--     Ada picked an emoji una-rs has no kind for, which is a like; Brook
--     votes it up and Cyrus down, and one score is of no known type;
--   Ada likes Brook's post in the closed group, and Dana reacted to the
--     event of post 1, which is post 1's;
--   comments: Ada likes Brook's comment on post 1 and reacted to it too,
--     and likes his comment on her timeline post, which Cyrus loves.
-- Skipped: marks on what wasn't imported (a post, an event of another
-- module, a comment of one, a comment by Ghost), on a repost, and a
-- guest's.
INSERT INTO bx_posts_votes_track (id, object_id, author_id, value, date) VALUES
  (1, 1, 2, 1, 1750010900),
  (2, 1, 1, 1, 1750012100),
  (3, 2, 3, 1, 1750021000);

INSERT INTO bx_posts_scores_track (id, object_id, author_id, type, date) VALUES
  (1, 1, 2, 'up', 1750012200),
  (2, 1, 3, 'up', 1750012300),
  (3, 1, 4, 'down', 1750012400);

INSERT INTO bx_timeline_reactions_track (id, object_id, author_id, reaction, value, date) VALUES
  (1, 4, 2, 'love', 1, 1750400500),
  (2, 4, 3, 'like', 1, 1750400600),
  (3, 4, 3, 'surprise', 1, 1750400700),
  (4, 9, 1, 'like', 1, 1750450500),
  (5, 1, 4, 'sadness', 1, 1750012600),
  (6, 14, 2, 'like', 1, 1750500500),
  (7, 11, 2, 'like', 1, 1750470500),
  (8, 4, 0, 'like', 1, 1750400800),
  (9, 4, 1, 'e_1f525', 1, 1750400900);

INSERT INTO bx_timeline_votes_track (id, object_id, author_id, value, date) VALUES
  (1, 4, 2, 1, 1750400400),
  (2, 4, 4, 1, 1750400450);

INSERT INTO bx_timeline_scores_track (id, object_id, author_id, type, date) VALUES
  (1, 4, 2, 'up', 1750400950),
  (2, 4, 3, 'down', 1750400960),
  (3, 4, 4, 'sideways', 1750400970);

INSERT INTO sys_cmts_votes_track (id, object_id, author_id, value, date) VALUES
  (1, 1, 1, 1, 1750011050),
  (2, 3, 1, 1, 1750401050),
  (3, 5, 2, 1, 1750501050),
  (4, 7, 1, 1, 1750011550);

INSERT INTO sys_cmts_reactions_track (id, object_id, author_id, reaction, value, date) VALUES
  (1, 3, 3, 'love', 1, 1750401060),
  (2, 1, 1, 'joy', 1, 1750011060);

-- Favorites. Brook keeps post 1 twice, the second time in a list of his,
-- which una-rs doesn't have: one favorite. Ada keeps the post in the closed
-- group and Cyrus a discussion. Skipped: a post that doesn't exist, and
-- Ghost's.
INSERT INTO bx_posts_favorites_lists (id, title, author_id, date, allow_view_favorite_list_to) VALUES
  (1, 'Walks', 2, 1750013000, '3');

INSERT INTO bx_posts_favorites_track (id, object_id, author_id, list_id, date) VALUES
  (1, 1, 2, 0, 1750012700),
  (2, 1, 2, 1, 1750013100),
  (3, 3, 1, 0, 1750031500),
  (4, 999, 2, 0, 1750013200),
  (5, 1, 6, 0, 1750013300);

INSERT INTO bx_forum_favorites_track (id, object_id, author_id, list_id, date) VALUES
  (1, 1, 3, 0, 1750201500);

-- Bans. UNA has no block between members: a ban is a context shutting a
-- profile out. The walkers banned Dana and the bakers Cyrus. Skipped: the
-- walkers' ban of Ghost, and the rows whose first party is a person
-- (Eli's of Flo, Ghost's of Ada, Ada's of a group), which UNA's
-- connections take and nothing in UNA checks.
INSERT INTO sys_profiles_conn_bans (id, module, initiator, content, added) VALUES
  (1, 'bx_groups', 8, 4, 1750005000),
  (2, 'bx_groups', 9, 3, 1750005100),
  (3, 'bx_persons', 5, 10, 1750005200),
  (4, 'bx_persons', 6, 1, 1750005300),
  (5, 'bx_groups', 8, 6, 1750005400),
  (6, 'bx_persons', 1, 8, 1750005500);

-- Dana mutes Cyrus: his posts stay out of her feeds. Skipped: Ghost's.
INSERT INTO bx_timeline_mute (id, initiator, content, mutual, added) VALUES
  (1, 4, 3, 0, 1750005600),
  (2, 6, 1, 0, 1750005700);

-- Reports. Open: Brook's of post 6, Cyrus's of timeline post 4 (a
-- moderator had started on it) and of Brook's comment there. Skipped: one a
-- moderator dealt with, and one of a post that doesn't exist.
INSERT INTO bx_posts_reports_track (id, object_id, author_id, type, text, date, checked_by, status) VALUES
  (1, 6, 2, 'spam', 'Looks like an advert.', 1750061000, 0, 0),
  (2, 1, 3, 'nude', '', 1750012800, 1, 2),
  (3, 999, 2, 'other', '', 1750012900, 0, 0);

INSERT INTO bx_timeline_reports_track (id, object_id, author_id, type, text, date, checked_by, status) VALUES
  (1, 4, 3, 'other', '<p>Not about the harbour.</p>', 1750402000, 1, 1);

INSERT INTO sys_cmts_reports_track (id, object_id, author_id, type, text, date, checked_by, status) VALUES
  (1, 3, 3, 'scam', '', 1750402100, 0, 0);

-- A picture in a comment: una-rs's comments hold none, so it is counted.
INSERT INTO sys_cmts_images2entries (id, system_id, cmt_id, image_id) VALUES
  (1, 3, 1, 1);

-- Events. UNA's are profiles too (13 to 16 here); una-rs's are items.
--   11: Ada's harbour clean-up, public, with a cover, a picture, a place,
--       a repeat (counted) and Brook and Cyrus going;
--   12: Brook's supper for members, which approves who joins: Dana asked
--       and wasn't let in yet; no zone, so UTC;
--   13: Ada's closed event, for her and Brook alone in UNA: private here;
--   14: Ada's walk in the public group;
--   15: by Ghost, who wasn't imported.
INSERT INTO sys_profiles (id, account_id, type, content_id, status) VALUES
  (13, 1, 'bx_events', 11, 'active'),
  (14, 2, 'bx_events', 12, 'active'),
  (15, 1, 'bx_events', 13, 'active'),
  (16, 1, 'bx_events', 14, 'active'),
  (17, 6, 'bx_events', 15, 'active');

INSERT INTO bx_events_data (id, author, added, changed, published, picture, cover, event_name, event_desc, date_start, date_end, timezone, location, join_confirmation, allow_view_to, views) VALUES
  (11, 1, 1751300000, 1751300000, 1751300000, 2, 1, 'Harbour clean-up', '<p>Bring <b>gloves</b>; we start at the slipway.</p>', 1800000000, 1800007200, 'Europe/London', '', 0, '3', 12),
  (12, 2, 1751310000, 1751310000, 1751310000, 0, 0, 'Bakers'' supper', 'Soup and the last loaves.', 1800100000, 1800100000, '', 'a:2:{s:13:"location_city";s:10:"Porthleven";s:16:"location_country";s:2:"GB";}', 1, '4', 0),
  (13, 1, 1751320000, 1751320000, 1751320000, 0, 0, 'Lighthouse keepers', 'Closed to its fans.', 1800200000, 1800203600, 'Europe/London', '', 0, 'c', 0),
  (14, 1, 1751330000, 1751330000, 1751330000, 0, 0, 'Saturday walk', 'With the walkers.', 1800300000, 1800310000, 'Europe/London', '', 0, '-8', 0),
  (15, 6, 1751340000, 1751340000, 1751340000, 0, 0, 'Ghost meeting', '', 1800400000, 1800400000, 'UTC', '', 0, '3', 0);

INSERT INTO bx_events_meta_locations (object_id, country, state, city, zip, street, street_number) VALUES
  (11, 'GB', '', 'Porthleven', 'TR13', 'Harbour Road', '2');

INSERT INTO bx_events_intervals (interval_id, event_id, repeat_year, repeat_month, repeat_week_of_month, repeat_day_of_month, repeat_day_of_week, repeat_stop) VALUES
  (1000, 11, 0, 0, 0, 0, 6, 0);

-- Fans: a row each way once a member is in; one row, not mutual, while
-- they ask. Brook is an administrator of his supper (counted).
INSERT INTO bx_events_fans (id, initiator, content, mutual, added) VALUES
  (1, 1, 13, 1, 1751300000),
  (2, 13, 1, 1, 1751300000),
  (3, 2, 13, 1, 1751301000),
  (4, 13, 2, 1, 1751301000),
  (5, 3, 13, 1, 1751302000),
  (6, 13, 3, 1, 1751302000),
  (7, 2, 14, 1, 1751310000),
  (8, 14, 2, 1, 1751310000),
  (9, 4, 14, 0, 1751311000),
  (10, 1, 15, 1, 1751320000),
  (11, 15, 1, 1, 1751320000),
  (12, 2, 15, 1, 1751321000),
  (13, 15, 2, 1, 1751321000),
  -- Skipped: Ghost isn't imported.
  (14, 6, 13, 1, 1751303000),
  (15, 13, 6, 1, 1751303000);

INSERT INTO bx_events_admins (id, group_profile_id, fan_id, role, added) VALUES
  (1, 14, 2, 1, 1751310000);

INSERT INTO bx_events_pics (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
  (1, 1, 'eventpic0001', 'a/b/cleanup-cover.png', 'slipway.png', 'image/png', 'png', 90, '12x12', 1751300010, 1751300010, 0),
  (2, 1, 'eventpic0002', 'a/b/cleanup-picture.png', 'gloves.png', 'image/png', 'png', 90, '12x12', 1751300020, 1751300020, 0);

INSERT INTO bx_events_cmts (cmt_id, cmt_parent_id, cmt_object_id, cmt_author_id, cmt_level, cmt_text, cmt_time) VALUES
  (2, 0, 11, 2, 0, 'I will bring bin bags.', 1751305000);

INSERT INTO bx_timeline_events (id, owner_id, `system`, type, action, object_id, object_owner_id, object_privacy_view, content, title, description, date, published, reacted, status, status_admin, pinned, sticked, promoted) VALUES
  (23, 1, 1, 'bx_events', 'added', 11, 1, '3', 'a:0:{}', '', '', 1751300000, 1751300000, 1751300000, 'active', 'active', 0, 0, 0),
  -- Brook's post on the clean-up's timeline, for anyone: UNA shows it to
  -- whoever may see the event, and here it is his alone.
  (24, 13, 0, 'timeline_common_post', '', 2, 2, '3', 'a:1:{s:4:"text";s:23:"Meet at the slipway, 9.";}', 'Meet at the slipway, 9.', '', 1751301000, 1751301000, 1751301000, 'active', 'active', 0, 0, 0),
  -- Cyrus's on Brook's timeline, for anyone: Brook's profile is for his
  -- friends, so UNA shows it to them alone; here it is Cyrus's alone.
  (25, 2, 0, 'timeline_common_post', '', 3, 3, '3', 'a:1:{s:4:"text";s:17:"Best loaf in town";}', 'Best loaf in town', '', 1751302000, 1751302000, 1751302000, 'active', 'active', 0, 0, 0);

-- Messenger. Talk 1 is the site's own (a set), 4 a page's and 6 a
-- group's: none has a list of who reads it. Talk 2 is Ada and Brook's,
-- direct; 3 is Ada's "Pier crew" with Brook and Cyrus; 5 a thread of jot 6,
-- for Ada and Cyrus.
INSERT INTO bx_messenger_lots (id, title, url, type, created, updated, author, participants, class, parent_jot, hash) VALUES
  (1, '_bx_messenger_lots_class_my_members', '', 3, 1751400000, 1751400000, 0, '', 'members', 0, 'aaaaaaaaaa'),
  (2, '', '', 2, 1751500000, 1751500600, 1, '1,2', 'custom', 0, 'bbbbbbbbbb'),
  (3, 'Pier crew', '', 2, 1751510000, 1751510300, 1, '2,3', 'custom', 0, 'cccccccccc'),
  (4, 'Front page', 'i=index', 1, 1751520000, 1751520000, 1, '1,3', 'custom', 0, 'dddddddddd'),
  (5, '', '', 2, 1751515000, 1751515000, 1, '1,3', 'custom', 6, 'eeeeeeeeee'),
  (6, 'Walkers', 'i=view-group-profile&id=1', 4, 1751530000, 1751530000, 1, '1,3', 'custom', 0, 'ffffffffff');

-- Jots. In talk 2: Brook replies to Ada, deletes one (UNA's trash keeps
-- its text) and Ada edits one; a call and a GIF have nothing una-rs shows.
-- In talk 3: Ada's has a photo; Eli wrote before he left; Ghost isn't
-- imported.
INSERT INTO bx_messenger_jots (id, lot_id, message, created, user_id, attachment_type, attachment, last_edit, edit_by, trash, vc, reply) VALUES
  (1, 2, 'Coffee at the pier?', 1751500100, 1, '', '', 0, 0, 0, 0, 0),
  (2, 2, 'Yes, at <b>nine</b>.<br/>I''ll be early.', 1751500200, 2, '', '', 0, 0, 0, 0, 1),
  (3, 2, 'See you there', 1751500300, 1, '', '', 0, 0, 0, 0, 0),
  (4, 2, 'Wrong chat, sorry', 1751500400, 2, '', '', 1751500450, 2, 1, 0, 0),
  (5, 2, 'Bring the tide table', 1751500500, 1, '', '', 1751500600, 1, 0, 0, 0),
  (6, 3, 'Crew meeting on Friday', 1751510000, 1, '', 'a:1:{s:5:"files";a:1:{i:0;s:8:"rope.png";}}', 0, 0, 0, 0, 0),
  (7, 3, 'I''ll bring rope', 1751510100, 3, '', '', 0, 0, 0, 0, 0),
  (8, 3, 'Me too', 1751510200, 2, '', '', 0, 0, 0, 0, 0),
  (9, 3, 'Count me out after this one', 1751510050, 5, '', '', 0, 0, 0, 0, 0),
  (10, 4, 'Hello, everyone', 1751520100, 1, '', '', 0, 0, 0, 0, 0),
  (11, 5, 'Which rope?', 1751515100, 3, '', '', 0, 0, 0, 0, 0),
  (12, 2, '', 1751500700, 1, '', '', 0, 0, 0, 1, 0),
  (13, 3, '', 1751510250, 1, '', 'a:1:{s:5:"giphy";s:6:"abc123";}', 0, 0, 0, 0, 0),
  (14, 3, 'Boo', 1751510260, 6, '', '', 0, 0, 0, 0, 0);

INSERT INTO bx_messenger_files (id, profile_id, jot_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
  (1, 1, 6, 'jotfile0001', 'a/b/rope.png', 'rope.png', 'image/png', 'png', 90, '12x12', 1751510000, 1751510000, 1);

-- Brook muted talk 2; Ada starred talk 3.
INSERT INTO bx_messenger_users_info (lot_id, user_id, params, star) VALUES
  (2, 2, 'a:1:{s:12:"notification";i:1;}', 0),
  (3, 1, '', 1);

-- Unread: Brook hasn't read Ada's last in talk 2; in talk 3 Ada hasn't
-- read from jot 7 on, Brook from jot 6. No row: read to the end.
INSERT INTO bx_messenger_unread_jots (id, lot_id, first_jot_id, unread_count, user_id) VALUES
  (1, 2, 5, 1, 2),
  (2, 3, 7, 2, 1),
  (3, 3, 6, 3, 2);

INSERT INTO bx_messenger_jot_reactions (id, jot_id, native, emoji_id, user_id, added) VALUES
  (1, 1, '👍', '+1', 2, 1751500150);

INSERT INTO bx_messenger_saved_jots (jot_id, profile_id) VALUES
  (6, 2);

-- Conversations. 1: Brook's to Ada and Cyrus, who has it in the trash;
-- 2: Ada's to Cyrus, direct, with a file; 3: Ada's draft; 4: Ada's to
-- Dana, who deleted it. Brook's reply 3 waits for a moderator.
INSERT INTO bx_convos_conversations (id, author, added, changed, text, comments, last_reply_timestamp, last_reply_profile_id) VALUES
  (1, 2, 1751600000, 1751600000, '<p>Supper menu?</p>', 2, 1751600200, 2),
  (2, 1, 1751610000, 1751610000, 'Map for Sunday attached.', 0, 1751610000, 1),
  (3, 1, 1751620000, 1751620000, 'Not sent yet', 0, 1751620000, 1),
  (4, 1, 1751630000, 1751630000, 'Are you coming?', 0, 1751630000, 1);

INSERT INTO bx_convos_conv2folder (id, conv_id, folder_id, collaborator, read_comments) VALUES
  (1, 1, 1, 2, 0),
  (2, 1, 1, 1, -1),
  (3, 1, 4, 3, 1),
  (4, 2, 1, 1, 0),
  (5, 2, 1, 3, 0),
  (6, 3, 2, 1, 0),
  (7, 4, 1, 1, 0),
  -- Ada edited her draft: its recipient got a row in her folder, drafts,
  -- and never saw it.
  (8, 3, 2, 2, -1);

INSERT INTO bx_convos_cmts (cmt_id, cmt_parent_id, cmt_object_id, cmt_author_id, cmt_level, cmt_text, cmt_time) VALUES
  (1, 0, 1, 1, 0, 'Soup, please.', 1751600100),
  (2, 0, 1, 2, 0, 'Bread too.', 1751600200),
  (3, 0, 1, 2, 0, 'And cake?', 1751600300);

INSERT INTO bx_convos_files (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
  (1, 1, 'convofile0001', 'a/b/sunday-map.png', 'sunday-map.png', 'image/png', 'png', 90, '12x12', 1751610000, 1751610000, 0);

INSERT INTO sys_storage_ghosts (id, profile_id, object, content_id, created, `order`) VALUES
  (1, 1, 'bx_convos_files', 2, 1751610000, 0);

INSERT INTO sys_objects_cmts (ID, Name, Module, `Table`) VALUES
  (10, 'bx_convos', 'bx_convos', 'bx_convos_cmts');

INSERT INTO sys_cmts_ids (id, system_id, cmt_id, author_id, status_admin) VALUES
  (8, 10, 3, 2, 'pending');

INSERT INTO sys_objects_storage (object, engine, params, token_life, cache_control, levels, table_files, ext_mode, ext_allow, ext_deny, quota_size, current_size, quota_number, current_number, max_file_size, ts) VALUES
  ('bx_events_pics', 'Local', '', 360, 2592000, 3, 'bx_events_pics', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0),
  ('bx_messenger_files', 'Local', '', 360, 2592000, 3, 'bx_messenger_files', 'deny-allow', '', '', 0, 0, 0, 0, 0, 0),
  ('bx_convos_files', 'Local', '', 360, 2592000, 3, 'bx_convos_files', 'allow-deny', '', '', 0, 0, 0, 0, 0, 0);

-- Pages and menus. UNA's own pages (home, about, the posts' home) and a
-- page of a module una-rs doesn't have (a market's, counted); the site's
-- own from Studio's page builder (`module = 'custom'`): the harbour guide
-- with a block of each kind the importer reads, a page whose path una-rs
-- has (`/groups`, `uri_taken`), an old one tests delete in a copy, and one
-- for moderators and admins (192: levels 7 and 8).

INSERT INTO sys_objects_page (id, author, added, object, uri, title_system, title, module, layout_id, visible_for_levels, url, content_info, meta_title, meta_description, meta_keywords, meta_robots, inj_head, inj_footer, config_api, deletable, override_class_name, override_class_file) VALUES
  (1, 0, 0, 'sys_home', 'home', '_sys_page_title_system_home', '_sys_page_title_home', 'system', 21, 2147483647, 'page.php?i=home', '', '', '', '', '', '', '', '', 0, '', ''),
  (2, 0, 0, 'sys_about', 'about', '_sys_page_title_system_about', '_sys_page_title_about', 'system', 5, 2147483647, 'page.php?i=about', '', '', '', '', '', '', '', '', 0, '', ''),
  (3, 0, 0, 'bx_posts_home', 'posts-home', '_bx_posts_page_title_sys_home', '_bx_posts_page_title_home', 'bx_posts', 5, 2147483647, 'page.php?i=posts-home', '', '', '', '', '', '', '', '', 0, '', ''),
  (4, 0, 0, 'bx_market_home', 'market-home', '_bx_market_page_title_sys_home', '_bx_market_page_title_home', 'bx_market', 5, 2147483647, 'page.php?i=market-home', '', '', '', '', '', '', '', '', 0, '', ''),
  (10, 1, 1751700000, 'harbour-guide', 'harbour-guide', '', '_custom_page_harbour_guide', 'custom', 2, 2147483647, 'page.php?i=harbour-guide', '', '', 'Where to moor in Porthleven.', '', '', '', '', '', 1, '', ''),
  (11, 1, 1751700100, 'our-groups', 'groups', '', '_custom_page_groups', 'custom', 5, 2147483647, 'page.php?i=groups', '', '', '', '', '', '', '', '', 1, '', ''),
  (12, 1, 1751700200, 'old-regatta', 'old_regatta', '', '_custom_page_old_regatta', 'custom', 5, 2147483647, 'page.php?i=old_regatta', '', '', '', '', '', '', '', '', 1, '', ''),
  (13, 1, 1751700300, 'crew-notes', 'crew-notes', '', '_custom_page_crew_notes', 'custom', 5, 192, 'page.php?i=crew-notes', '', '', '', '', '', '', '', '', 1, '', '');

-- The harbour guide's blocks (layout 2: cell 1 the centre, 2 the bar on
-- the right): an HTML block with a script, a lang block in English and
-- Russian (design box 0: no title, background or padding), a raw block, a
-- service block una-rs has a kind for and one it hasn't, an HTML block
-- for members alone and hidden on phones, a picture and the footer menu.
-- On UNA's own pages: a block the site added to the home page (deletable)
-- and an installed one it switched off.
INSERT INTO sys_pages_blocks (id, object, cell_id, module, title_system, title, description, icon, header_icon, designbox_id, visible_for_levels, hidden_on, type, content, text, text_updated, help, config_api, deletable, copyable, active, `order`) VALUES
  (101, 'harbour-guide', 1, 'custom', '', '_custom_block_tides', 'Updated every morning', 'waves', '', 11, 2147483647, '', 'html', '<p>Tide tables are posted at the <strong>harbour office</strong>. See <a href="{url_root}page/old_regatta">the old regatta</a>, <a href="{url_root}page.php?i=about">about us</a> and <a href="{url_root}m/tides/rss">the feed</a>.</p><script>alert("tides")</script>', '', 0, '', '', 1, 0, 1, 1),
  (102, 'harbour-guide', 1, 'custom', '', '', '', '', '', 0, 2147483647, '', 'lang', '_custom_harbour_rules', '', 0, '', '', 1, 0, 1, 2),
  (103, 'harbour-guide', 1, 'custom', '', '_custom_block_raw', '', '', '', 11, 2147483647, '', 'raw', '<div class="tide-widget"><?php echo date("H:i"); ?></div>', '', 0, '', '', 1, 0, 1, 3),
  (104, 'harbour-guide', 2, 'bx_posts', '', '_custom_block_popular', '', '', '', 11, 2147483647, '', 'service', 'a:2:{s:6:"module";s:8:"bx_posts";s:6:"method";s:14:"browse_popular";}', '', 0, '', '', 1, 0, 1, 1),
  (105, 'harbour-guide', 2, 'bx_market', '', '_custom_block_market', '', '', '', 11, 2147483647, '', 'service', '{"module":"bx_market","method":"browse_featured"}', '', 0, '', '', 1, 0, 1, 2),
  (106, 'harbour-guide', 1, 'custom', '', '', '', '', '', 11, 2147483646, '1', 'html', '<p>Members moor free on Sundays.</p>', '', 0, '', '', 1, 0, 1, 4),
  (107, 'harbour-guide', 1, 'custom', '', '', '', '', '', 11, 2147483647, '', 'image', '5#center', '', 0, '', '', 1, 0, 1, 5),
  (108, 'harbour-guide', 2, 'custom', '', '', '', '', '', 11, 2147483647, '', 'menu', 'sys_footer', '', 0, '', '', 1, 0, 1, 3),
  (111, 'our-groups', 1, 'custom', '', '', '', '', '', 11, 2147483647, '', 'html', '<p>Join one of ours.</p>', '', 0, '', '', 1, 0, 1, 1),
  (121, 'old-regatta', 1, 'custom', '', '', '', '', '', 11, 2147483647, '', 'html', '<p>Results of the 2019 regatta.</p>', '', 0, '', '', 1, 0, 1, 1),
  (131, 'crew-notes', 1, 'custom', '', '', '', '', '', 11, 2147483647, '', 'html', '<p>The boathouse key is with Cyrus.</p>', '', 0, '', '', 1, 0, 1, 1),
  (201, 'sys_home', 3, 'custom', '', '', '', '', '', 11, 2147483647, '', 'html', '<p>Welcome to the harbour.</p>', '', 0, '', '', 1, 0, 1, 1),
  (202, 'sys_home', 3, 'system', '', '_sys_page_block_title_create_post', '', '', '', 11, 2147483647, '', 'service', 'a:2:{s:6:"module";s:6:"system";s:6:"method";s:20:"get_create_post_form";}', '', 0, '', '', 0, 1, 0, 2),
  (203, 'bx_posts_home', 1, 'bx_posts', '', '_bx_posts_page_block_title_recent_entries', '', '', '', 11, 2147483647, '', 'service', 'a:2:{s:6:"module";s:8:"bx_posts";s:6:"method";s:13:"browse_public";}', '', 0, '', '', 0, 1, 1, 1),
  (204, 'bx_market_home', 1, 'custom', '', '', '', '', '', 11, 2147483647, '', 'html', '<p>Stalls.</p>', '', 0, '', '', 1, 0, 1, 1);

-- Menu items: two of UNA's in the site menu (About switched off) and one
-- of a menu una-rs has none of; the site's own: the harbour guide in the
-- site menu, tide times in the footer (another site, in a new window, an
-- SVG icon), one in the member panel (no menu here), one to the page that
-- wasn't brought, the crew's for moderators and admins, and the old
-- regatta's (`{url_root}`).
INSERT INTO sys_menu_items (id, parent_id, set_name, module, name, title_system, title, link, onclick, target, icon, addon, markers, submenu_object, visible_for_levels, visibility_custom, hidden_on, config_api, active, copyable, `order`) VALUES
  (301, 0, 'sys_site', 'system', 'home', '_sys_menu_item_title_system_home', '_sys_menu_item_title_home', '', '', '', 'home', '', '', '', 2147483647, '', '1', '', 1, 1, 1),
  (302, 0, 'sys_site', 'system', 'about', '_sys_menu_item_title_system_about', '_sys_menu_item_title_about', 'page.php?i=about', '', '', 'info-circle', '', '', '', 2147483647, '', '', '', 0, 1, 9999),
  (303, 0, 'sys_site_panel', 'system', 'member-avatar', '_sys_menu_item_title_system_member_avatar', '', '', '', '', '', '', '', '', 2147483646, '', '', '', 1, 0, 1),
  (311, 0, 'sys_site', 'custom', 'harbour-guide', '', '_custom_menu_harbour_guide', 'page.php?i=harbour-guide', '', '', 'anchor', '', '', '', 2147483647, '', '', '', 1, 1, 5),
  (312, 0, 'sys_footer', 'custom', 'tides', '', '_custom_menu_tides', 'https://tides.example.org/porthleven', '', '_blank', '<svg viewBox="0 0 8 8"><path d="M0 4h8"/></svg>', '', '', '', 2147483647, '', '', '', 1, 1, 10),
  (313, 0, 'sys_site_panel', 'custom', 'panel-link', '', '_custom_menu_panel', 'page.php?i=harbour-guide', '', '', '', '', '', '', 2147483647, '', '', '', 1, 1, 3),
  (314, 0, 'sys_site', 'custom', 'our-groups', '', '_custom_menu_groups', 'page.php?i=groups', '', '', '', '', '', '', 2147483647, '', '', '', 1, 1, 6),
  (315, 0, 'sys_site', 'custom', 'crew', '', '_custom_menu_crew', 'page/crew-notes', '', '', 'key', '', '', '', 192, '', '', '', 1, 1, 7),
  (316, 0, 'sys_site', 'custom', 'old-regatta', '', '_custom_menu_old_regatta', '{url_root}page.php?i=old_regatta', '', '', '', '', '', '', 2147483647, '', '', '', 1, 1, 8);

-- Their words, filed under Custom as Studio files them; the harbour
-- guide's title, its tides block, its rules and its menu item are in
-- Russian too, the rest in English. `_bx_posts_page_title_home` was
-- worded again in Studio, which filed it under Custom: nothing imported
-- uses it, so it is counted.
INSERT INTO sys_localization_keys (ID, IDCategory, `Key`) VALUES
  (100, 2, '_custom_page_harbour_guide'),
  (101, 2, '_custom_page_groups'),
  (102, 2, '_custom_page_old_regatta'),
  (103, 2, '_custom_page_crew_notes'),
  (104, 2, '_custom_block_tides'),
  (105, 2, '_custom_harbour_rules'),
  (106, 2, '_custom_block_raw'),
  (107, 2, '_custom_block_popular'),
  (108, 2, '_custom_block_market'),
  (109, 2, '_custom_menu_harbour_guide'),
  (110, 2, '_custom_menu_tides'),
  (111, 2, '_custom_menu_panel'),
  (112, 2, '_custom_menu_groups'),
  (113, 2, '_custom_menu_crew'),
  (114, 2, '_custom_menu_old_regatta'),
  (115, 2, '_bx_posts_page_title_home');

INSERT INTO sys_localization_strings (IDKey, IDLanguage, `String`) VALUES
  (100, 1, 'Harbour guide'), (100, 2, 'Путеводитель по гавани'),
  (101, 1, 'Our groups'),
  (102, 1, 'Old regatta'),
  (103, 1, 'Crew notes'),
  (104, 1, 'Tides'), (104, 2, 'Приливы'),
  (105, 1, '<p>Moor <em>bow</em> first.</p>'), (105, 2, '<p>Швартуйтесь <em>носом</em>.</p>'),
  (106, 1, 'Tide clock'),
  (107, 1, 'Popular posts'),
  (108, 1, 'Market stalls'),
  (109, 1, 'Harbour guide'), (109, 2, 'Гавань'),
  (110, 1, 'Tide times'),
  (111, 1, 'Panel link'),
  (112, 1, 'Our groups'),
  (113, 1, 'Crew'),
  (114, 1, 'Old regatta'),
  (115, 1, 'Harbour news');
