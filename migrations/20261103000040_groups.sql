-- Groups: context profiles people join and post into. The group's name,
-- handle and status live in `profiles` (kind 'group').

CREATE TYPE group_visibility AS ENUM ('public', 'closed', 'secret');
CREATE TYPE group_join_policy AS ENUM ('open', 'approval', 'invite');
CREATE TYPE group_post_policy AS ENUM ('members', 'admins');
CREATE TYPE group_role AS ENUM ('owner', 'admin', 'moderator', 'member');
CREATE TYPE membership_status AS ENUM ('active', 'pending', 'invited', 'banned');

CREATE TABLE groups (
    id           bigint PRIMARY KEY REFERENCES profiles (id) ON DELETE CASCADE,
    -- public: anyone sees it and its public posts. closed: anyone sees the
    -- group, only members see posts. secret: only members know it exists.
    visibility   group_visibility NOT NULL DEFAULT 'public',
    join_policy  group_join_policy NOT NULL DEFAULT 'open',
    post_policy  group_post_policy NOT NULL DEFAULT 'members',
    member_count integer NOT NULL DEFAULT 0 CHECK (member_count >= 0),
    created_at   timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX groups_discover ON groups (member_count DESC, id DESC) WHERE visibility <> 'secret';

CREATE TABLE group_members (
    group_id   bigint NOT NULL REFERENCES groups (id) ON DELETE CASCADE,
    profile_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    role       group_role NOT NULL DEFAULT 'member',
    status     membership_status NOT NULL,
    invited_by bigint REFERENCES profiles (id) ON DELETE SET NULL,
    joined_at  timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (group_id, profile_id)
);
CREATE INDEX group_members_by_profile ON group_members (profile_id, group_id) WHERE status = 'active';
CREATE INDEX group_members_list ON group_members (group_id, status, updated_at DESC, profile_id DESC);
-- Exactly one owner per group.
CREATE UNIQUE INDEX group_members_owner ON group_members (group_id) WHERE role = 'owner';

-- Shareable invite links. Only the token's hash is stored.
CREATE TABLE group_invite_links (
    id         bigint PRIMARY KEY,
    group_id   bigint NOT NULL REFERENCES groups (id) ON DELETE CASCADE,
    token_hash bytea NOT NULL UNIQUE,
    created_by bigint REFERENCES profiles (id) ON DELETE SET NULL,
    max_uses   integer CHECK (max_uses > 0),
    uses       integer NOT NULL DEFAULT 0,
    expires_at timestamptz NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX group_invite_links_group ON group_invite_links (group_id);
