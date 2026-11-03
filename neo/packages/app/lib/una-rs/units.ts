/**
 * una-rs items in the shapes NEO's UNA units render: `general-content-list` cards and
 * the data of `entity_text` / `entity_author` elements.
 */
import type { Schema } from 'una-rs-client';

type Profile = Schema<'Profile'>;
type Media = Schema<'Media'>;

/** UNA's `author_data`. */
export type AuthorData = { id: string; display_name: string; url: string; url_avatar: string; module: string };

/** A UNA content unit, as `general-content-list` reads it. */
export type ContentUnit = {
    id: string;
    module: string;
    module_title: string;
    added: number;
    author: string;
    author_data: AuthorData | null;
    title: string;
    url: string;
    image: string | false;
    summary_plain: string;
    meta: { object: string; title: string; config: string; persistent: number; params: never[]; items: any[] };
    labels: never[];
    location: never[];
};

const MODULES: Record<string, string> = {
    post: 'bx_posts',
    discussion: 'bx_forum',
    feed_post: 'bx_timeline',
    comment: 'bx_posts',
    group: 'bx_groups',
    person: 'bx_persons',
    organization: 'bx_organizations',
};

export function moduleOf(kind: string): string {
    return MODULES[kind] ?? 'una_rs';
}

/** Unix seconds, as UNA sends times. */
export function unix(time?: string | null): number {
    if (!time) return 0;
    const ms = Date.parse(time);
    return Number.isNaN(ms) ? 0 : Math.floor(ms / 1000);
}

/** The page a content item opens on, or '' when una-rs has none for its kind. */
export function itemUrl(kind: string, id: string): string {
    switch (kind) {
        case 'post':
            return `/posts/${id}`;
        case 'discussion':
            return `/discussions/${id}`;
        default:
            return '';
    }
}

export function authorData(profile?: Profile | null): AuthorData | null {
    if (!profile) return null;
    const isGroup = profile.kind === 'group';
    return {
        id: profile.id,
        display_name: profile.display_name,
        url: isGroup ? `/groups/${profile.id}` : `/profiles/${profile.id}`,
        url_avatar: '',
        module: moduleOf(profile.kind),
    };
}

/** A display image for a card: the medium variant of the first image, if any. */
function imageOf(media?: Media[] | null): string | false {
    const image = media?.find((m) => m.kind === 'image');
    if (!image) return false;
    const variants = image.variants as Record<string, { url?: string }> | undefined;
    return variants?.medium?.url || variants?.large?.url || variants?.thumb?.url || false;
}

function meta(author: AuthorData | null, added: number) {
    const items: any[] = [];
    if (author) {
        items.push({ id: 1, name: 'author', display_type: 'link', content_type: 'profile', title: '', link: '', primary: 0, data: author });
    }
    items.push({ id: 2, name: 'date', display_type: 'link', content_type: 'time', title: added, link: '', primary: 0 });
    return { object: 'una_rs_snippet_meta', title: '', config: '', persistent: 0, params: [] as never[], items };
}

function unit(fields: {
    id: string;
    kind: string;
    added: number;
    author: Profile | null | undefined;
    title: string;
    summary: string;
    url: string;
    image: string | false;
}): ContentUnit {
    const author = authorData(fields.author);
    return {
        id: fields.id,
        module: moduleOf(fields.kind),
        module_title: fields.kind.replace('_', ' '),
        added: fields.added,
        author: author?.id ?? '',
        author_data: author,
        title: fields.title,
        url: fields.url,
        image: fields.image,
        summary_plain: fields.summary,
        meta: meta(author, fields.added),
        labels: [],
        location: [],
    };
}

/** First words of `text` for a card title. */
function headline(text: string, words = 12): string {
    const parts = text.trim().split(/\s+/);
    return parts.length > words ? parts.slice(0, words).join(' ') + '…' : parts.join(' ');
}

export function activityUnit(activity: Schema<'Activity'>): ContentUnit {
    const item = activity.object;
    const card = item.card;
    return unit({
        // The item, not the activity: opening the card shows the post.
        id: item.id,
        kind: item.kind,
        added: unix(activity.created_at),
        author: activity.actor ?? item.author,
        title: card.title || headline(card.text),
        summary: card.title ? card.text : '',
        url: itemUrl(item.kind, item.id),
        image: imageOf(item.media),
    });
}

export function postUnit(post: Schema<'Post'>): ContentUnit {
    return unit({
        id: post.id,
        kind: 'post',
        added: unix(post.published_at ?? post.created_at),
        author: post.author,
        title: post.title,
        summary: post.summary,
        url: itemUrl('post', post.id),
        image: imageOf(post.cover ? [post.cover, ...post.media] : post.media),
    });
}

export function discussionUnit(discussion: Schema<'Discussion'>): ContentUnit {
    return unit({
        id: discussion.id,
        kind: 'discussion',
        added: unix(discussion.last_activity_at),
        author: discussion.author,
        title: discussion.title,
        summary: discussion.excerpt,
        url: itemUrl('discussion', discussion.id),
        image: false,
    });
}

export function groupUnit(group: Schema<'Group'>): ContentUnit {
    const self: Profile = {
        id: group.id,
        kind: 'group',
        handle: group.handle,
        display_name: group.display_name,
        about: group.about,
        status: 'active',
        created_at: group.created_at,
    } as Profile;
    return unit({
        id: group.id,
        kind: 'group',
        added: unix(group.created_at),
        author: self,
        title: group.display_name,
        summary: group.about,
        url: `/groups/${group.id}`,
        image: false,
    });
}

export function commentUnit(comment: Schema<'Comment'>): ContentUnit {
    return unit({
        id: comment.id,
        kind: 'comment',
        added: unix(comment.created_at),
        author: comment.author,
        title: '',
        summary: comment.body,
        url: '',
        image: false,
    });
}

export function notificationUnit(note: Schema<'Notification'>): ContentUnit {
    const others = note.actors > 1 ? ` and ${note.actors - 1} more` : '';
    return unit({
        id: note.id,
        kind: 'notification',
        added: unix(note.updated_at),
        author: note.actor,
        title: (note.actor?.display_name ?? '') + others,
        summary: note.kind,
        url: '',
        image: false,
    });
}

/** `entity_text` data: the item's title and sanitized HTML. */
export function entityText(fields: { id: string; title: string; html: string; added: number; author?: Profile | null }) {
    return {
        id: fields.id,
        title: fields.title,
        entry_title: fields.title,
        text: fields.html,
        entry_text: fields.html,
        added: fields.added,
        author: fields.author?.id ?? '',
        badges: [],
        images_edit: [],
    };
}

/** `entity_author` data, without UNA's action menu. */
export function entityAuthor(author: Profile | null | undefined, added: number) {
    return {
        author_data: authorData(author),
        entry_date: added,
        entry_context: '',
        menu_manage: { object: 'una_rs_view_actions', title: '', config: '', persistent: 0, params: [], items: [] },
    };
}
