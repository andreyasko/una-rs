/**
 * Groups for a member (docs/web-member-groups.md): what the viewer may do
 * in a group by what the API answered (`Group.viewer`), what may be done to
 * each member by the viewer's role, the content lists, the lists' pages and
 * what a form sends. Which address is which is routes.ts. Pure, with type imports only:
 * scripts/test-groups.mjs runs it in Node.
 *
 * Every rule here is the server's (modules/groups/src/members.rs): nobody
 * acts on a member whose role is equal to or above their own, only the
 * owner names admins and gives the group away, requests and bans are
 * moderators'. The server checks them again on every write; this only
 * decides what is offered.
 */
import type { Schemas } from '../app/api';
import type { Section } from './routes';

export type Group = Schemas['Group'];
export type Member = Schemas['Member'];
export type Role = Schemas['Role'];
export type MemberStatus = Schemas['MemberStatus'];

/** The sections the viewer is shown, in order: settings for those who may edit the group. */
export function sections(group: Pick<Group, 'viewer'>): Section[] {
    const all: Section[] = ['timeline', 'about', 'members', 'content'];
    return group.viewer?.can_edit ? [...all, 'settings'] : all;
}

/** How the viewer stands with the group: what the join button says and does. */
export type Standing =
    /** Not in it: joins at once (`open`), asks (`approval`), or can't by themselves (`invite`). */
    | { kind: 'outside'; join: 'join' | 'ask' | null }
    | { kind: 'pending' }
    | { kind: 'invited' }
    | { kind: 'member'; role: Role }
    | { kind: 'banned' };

export function standing(group: Pick<Group, 'viewer' | 'join_policy'>): Standing {
    const v = group.viewer;
    if (!v) return { kind: 'outside', join: group.join_policy === 'open' ? 'join' : group.join_policy === 'approval' ? 'ask' : null };
    if (v.status === 'active') return { kind: 'member', role: v.role };
    if (v.status === 'pending') return { kind: 'pending' };
    if (v.status === 'invited') return { kind: 'invited' };
    return { kind: 'banned' };
}

/** What the viewer may do with the group, by the API's answer (`viewer`), and the join button's rule. */
export type GroupMay = {
    join: 'join' | 'ask' | 'accept' | null;
    /** Withdraw a request, decline an invitation, or leave: the owner leaves only by giving the group away first. */
    leave: 'cancel' | 'decline' | 'leave' | null;
    invite: boolean;
    moderate: boolean;
    edit: boolean;
    remove: boolean;
    chat: boolean;
};

export function groupMay(group: Pick<Group, 'viewer' | 'join_policy'>): GroupMay {
    const s = standing(group);
    const v = group.viewer;
    const member = s.kind === 'member';
    return {
        join: s.kind === 'outside' ? s.join : s.kind === 'invited' ? 'accept' : null,
        leave: s.kind === 'pending' ? 'cancel' : s.kind === 'invited' ? 'decline' : member && s.role !== 'owner' ? 'leave' : null,
        invite: !!v?.can_invite,
        moderate: !!v?.can_moderate,
        edit: !!v?.can_edit,
        remove: !!v?.can_delete,
        chat: member,
    };
}

/** The group as it stands after a join that answered `status`, before the API is asked again. */
export function joined(group: Group, status: MemberStatus): Group {
    if (group.viewer?.status === status) return group;
    const now = status === 'active';
    // Someone who joins is a member: they post where members do, and invite into an open group.
    return {
        ...group,
        member_count: group.member_count + (now ? 1 : 0),
        viewer: { status, role: 'member', can_post: now && group.post_policy === 'members', can_edit: false, can_moderate: false, can_invite: now && group.join_policy === 'open', can_delete: false },
    };
}

/** The group after the viewer left it, withdrew their request or declined. */
export const left = (group: Group): Group => ({ ...group, member_count: group.member_count - (group.viewer?.status === 'active' ? 1 : 0), viewer: null });

const RANK: Record<Role, number> = { owner: 0, admin: 1, moderator: 2, member: 3 };

/** Whether `a` outranks `b` (the owner outranks everyone; nobody outranks themselves' role). */
export const outranks = (a: Role, b: Role): boolean => RANK[a] < RANK[b];

/** What the viewer, acting as `role` in the group, may do to a member's row. */
export type MemberAction = 'approve' | 'decline' | 'withdraw' | 'remove' | 'ban' | 'unban' | 'make_admin' | 'make_moderator' | 'make_member' | 'make_owner';

/**
 * The actions on `member` for a viewer whose active role is `role` (null: none) and whose profile is `self`.
 * Requests, invitations and bans are moderators'; a member's role is changed by admins, to roles below their
 * own (only the owner names admins); ownership is the owner's to give, to an active member. A ban is lifted by
 * a role at least the one that placed it, which the list doesn't say: unban is offered to moderators, and the
 * server's refusal (`role_too_high`) is shown.
 */
export function memberActions(role: Role | null, self: string | null | undefined, member: Pick<Member, 'role' | 'status'> & { profile: { id: string } }): MemberAction[] {
    if (!role || member.profile.id === self || RANK[role] > RANK.moderator) return [];
    switch (member.status) {
        case 'pending':
            return ['approve', 'decline'];
        case 'invited':
            return ['withdraw'];
        case 'banned':
            return ['unban'];
        case 'active': {
            if (!outranks(role, member.role)) return [];
            const out: MemberAction[] = [];
            if (RANK[role] <= RANK.admin) {
                for (const to of ['admin', 'moderator', 'member'] as const) if (to !== member.role && outranks(role, to)) out.push(`make_${to}`);
            }
            if (role === 'owner') out.push('make_owner');
            out.push('remove', 'ban');
            return out;
        }
    }
}

/** The member lists a viewer is shown: everyone sees who is in; moderators also who asked, who was invited and who is banned. */
export const memberTabs = (moderate: boolean): MemberStatus[] => (moderate ? ['active', 'pending', 'invited', 'banned'] : ['active']);

/** The kinds of what is posted in a group, each listed by its own route with `context` (`GET /posts?context=`). */
export const CONTENT_KINDS = ['posts', 'discussions', 'events', 'photos', 'videos', 'files', 'albums'] as const;
export type ContentKind = (typeof CONTENT_KINDS)[number];

/** The route of a kind's page of what was posted in the group. */
export function contentPath(kind: ContentKind, group: string, cursor: string | null): string {
    // Each in its list's own order: discussions by their last activity, events the coming ones first.
    const q = new URLSearchParams({ context: group, limit: '20' });
    if (cursor) q.set('cursor', cursor);
    return `/${kind}?${q.toString()}`;
}

/** One row of a kind's list as the section shows it, whatever the kind's own shape. */
export type ContentRow = { id: string; kind: string; title: string; author: Schemas['Profile'] | null; at: string | null; href: string };

const ITEM_BASE: Record<string, string> = { post: 'posts', discussion: 'discussions', event: 'events', photo: 'photos', video: 'videos', file: 'files', album: 'albums' };
const SINGULAR: Record<ContentKind, string> = { posts: 'post', discussions: 'discussion', events: 'event', photos: 'photo', videos: 'video', files: 'file', albums: 'album' };

export function contentRow(kind: ContentKind, item: Record<string, unknown>): ContentRow {
    const one = typeof item.kind === 'string' && Object.hasOwn(ITEM_BASE, item.kind) ? item.kind : SINGULAR[kind];
    const title = [item.title, item.summary, item.excerpt].find((x): x is string => typeof x === 'string' && x.trim() !== '') ?? '';
    const at = [item.starts_at, item.published_at, item.created_at].find((x): x is string => typeof x === 'string') ?? null;
    const id = String(item.id);
    return { id, kind: one, title: title.trim(), author: (item.author as Schemas['Profile'] | null | undefined) ?? null, at, href: `/${ITEM_BASE[one]}/${id}` };
}

/** A list read page by page: what is shown, and the cursor of the next page. Ids already shown aren't shown twice. */
export type Paged<T> = { items: T[]; next: string | null };

export function addPage<T>(list: Paged<T>, page: { items: T[]; next_cursor: string | null }, key: (item: T) => string): Paged<T> {
    const seen = new Set(list.items.map(key));
    return { items: [...list.items, ...page.items.filter((x) => !seen.has(key(x)))], next: page.next_cursor };
}

/** The list after one row's change: gone from it, or replaced. */
export const withoutRow = <T>(list: Paged<T>, key: (item: T) => string, id: string): Paged<T> => ({ ...list, items: list.items.filter((x) => key(x) !== id) });

/** A group's fields for the create and edit forms, in the order they are shown. */
export const POLICIES = {
    visibility: ['public', 'closed', 'secret'],
    join_policy: ['open', 'approval', 'invite'],
    post_policy: ['members', 'admins'],
} as const satisfies Record<string, readonly string[]>;

export type Details = { display_name: string; handle: string; about: string; visibility: Group['visibility']; join_policy: Group['join_policy']; post_policy: Group['post_policy'] };

/** What a form's fields change of `group`: only what differs, so an edit never writes what it didn't touch. A new group sends them all. */
export function changes(group: Group | null, now: Details): Partial<Details> & { handle?: string | null } {
    const handle = now.handle.trim().replace(/^@/, '');
    if (!group) {
        const out: Partial<Details> & { handle?: string | null } = { display_name: now.display_name.trim(), about: now.about.trim(), visibility: now.visibility, join_policy: now.join_policy, post_policy: now.post_policy };
        if (handle) out.handle = handle;
        return out;
    }
    const out: Partial<Details> & { handle?: string } = {};
    if (now.display_name.trim() !== group.display_name) out.display_name = now.display_name.trim();
    if (handle && handle !== (group.handle ?? '')) out.handle = handle;
    if (now.about.trim() !== group.about) out.about = now.about.trim();
    for (const k of ['visibility', 'join_policy', 'post_policy'] as const) if (now[k] !== group[k]) (out as Record<string, string>)[k] = now[k];
    return out;
}

/** Whether a typed name confirms deleting the group: the same name, spaces at the ends and letter case aside. */
export const confirmsName = (typed: string, name: string): boolean => typed.trim().toLocaleLowerCase() === name.trim().toLocaleLowerCase() && name.trim() !== '';

/** An invite link's address, as una-rs made it; a token alone gives this site's own. */
export const linkUrl = (link: { url?: string | null; token: string }, origin: string, group: string): string =>
    typeof link.url === 'string' && /^https?:\/\//.test(link.url) ? link.url : `${origin}/groups/${group}/join?token=${encodeURIComponent(link.token)}`;
