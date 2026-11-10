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

-- Languages and the names of categories.

INSERT INTO sys_localization_languages (ID, Name, Flag, Title, Direction, LanguageCountry, Enabled) VALUES
  (1, 'en', 'gb', 'English', 'LTR', 'en-GB', 1),
  (2, 'ru', 'ru', 'Русский', 'LTR', 'ru-RU', 1);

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
-- Ada's is "correct horse", Brook's "battery staple".

INSERT INTO sys_accounts (id, profile_id, name, email, email_confirmed, password, salt, role, lang_id, added, changed, logged, locked) VALUES
  (1, 1, 'Ada', 'ada@example.test', 1, '820bdbaf7d2a6dc8b327872b554b5072990fa634', 's4ltAda', 3, 1, 1750000000, 1750000100, 1760000000, 0),
  (2, 2, 'Brook', 'Brook@Example.test', 1, '1487622412d4acfdf1fb4155516096b2dbb096f8', 'pepperB', 1, 2, 1750000200, 1750000200, 1759000000, 0),
  (3, 3, 'Cyrus', 'cyrus@example.test', 0, 'aa5e9e0e7c3bd0e7d4c9a8c3e8b5b7f1e0f2a3b4', 'saltC', 1, 0, 1750000300, 1750000300, 0, 0),
  (4, 4, 'Dana', 'dana@example.test', 1, 'bb5e9e0e7c3bd0e7d4c9a8c3e8b5b7f1e0f2a3b4', 'saltD', 1, 1, 1750000400, 1750000400, 0, 1),
  (5, 5, 'Eli', 'eli@example.test', 1, '', '', 1, 1, 1750000500, 1750000500, 0, 0),
  -- Skipped: no email.
  (6, 6, 'Ghost', '', 0, '', '', 1, 1, 1750000600, 1750000600, 0, 0),
  (7, 10, 'Flo', 'flo@example.test', 1, 'cc5e9e0e7c3bd0e7d4c9a8c3e8b5b7f1e0f2a3b4', 'saltF', 1, 1, 1750000700, 1750000700, 0, 0);

-- Profiles: people, an organization and two groups. Profile 6 belongs to
-- the account without an email, so it and everything it wrote are skipped.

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
  (10, 7, 'bx_persons', 7, 'active');

INSERT INTO bx_persons_data (id, author, added, changed, fullname, description) VALUES
  (1, 1, 1750000000, 1750000100, 'Ada Quill', '<p>Walks the <b>north pier</b> every morning.</p>'),
  (2, 2, 1750000200, 1750000200, 'Brook Ferrier', 'Bakes bread at night.'),
  (3, 3, 1750000300, 1750000300, 'Cyrus Vale', ''),
  (4, 4, 1750000400, 1750000400, 'Dana Wren', 'Account locked in UNA.'),
  (5, 5, 1750000500, 1750000500, 'Eli Marsh', 'Waiting for approval.'),
  (6, 6, 1750000600, 1750000600, 'Ghost Writer', ''),
  (7, 10, 1750000700, 1750000700, '', 'No name given; imports as Member 10.');

INSERT INTO bx_organizations_data (id, author, added, changed, org_name, org_desc) VALUES
  (1, 1, 1750001000, 1750001000, 'Quill & Co', '<p>Maps and charts of the coast.</p>');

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

-- Membership levels: Brook premium until 2099, Cyrus a moderator, Flo
-- suspended; Dana's premium expired and is ignored.
INSERT INTO sys_acl_levels_members (IDMember, IDLevel, DateStarts, DateExpires, State, TransactionID) VALUES
  (2, 9, '2025-06-01 00:00:00', '2099-01-01 00:00:00', '', ''),
  (3, 7, '2025-06-01 00:00:00', NULL, '', ''),
  (10, 6, '2025-06-01 00:00:00', NULL, '', ''),
  (4, 9, '2019-01-01 00:00:00', '2020-01-01 00:00:00', '', '');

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
-- closed group, 4 awaits a moderator, 5 is scheduled for 2100, 8 used a
-- privacy setting una-rs doesn't have, 9 is for friends and 10 is hidden.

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
  -- Events of modules una-rs doesn't have: counted, not imported.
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
