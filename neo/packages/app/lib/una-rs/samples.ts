/**
 * Sample data for Studio's live page preview: what a block shows when it has
 * no data of its own yet (an empty list, or an item page previewed without
 * an item). Typed by the generated client, so a schema change that breaks a
 * sample fails the type check. Only the preview uses it; samples are marked
 * so the preview can say they aren't real.
 */
import type { BlockData, BlockKind, Schema } from './client';

type ResolvedPage = Schema<'ResolvedPage'>;
type ResolvedBlock = Schema<'ResolvedBlock'>;

type Profile = Schema<'Profile'>;
type Media = Schema<'Media'>;

const DAY = 24 * 60 * 60 * 1000;
const at = (daysAgo: number) => new Date(Date.UTC(2026, 10, 5) - daysAgo * DAY).toISOString();

/** A soft gradient picture, drawn inline so the preview needs no files. */
function picture(hue: number, width = 1200, height = 800): string {
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="hsl(${hue} 70% 72%)"/><stop offset="1" stop-color="hsl(${(hue + 40) % 360} 65% 45%)"/></linearGradient></defs><rect width="100%" height="100%" fill="url(#g)"/><circle cx="${width * 0.72}" cy="${height * 0.32}" r="${height * 0.14}" fill="hsl(${hue} 90% 92% / .7)"/><path d="M0 ${height * 0.78} L${width * 0.32} ${height * 0.5} L${width * 0.56} ${height * 0.7} L${width * 0.78} ${height * 0.46} L${width} ${height * 0.66} V${height} H0Z" fill="hsl(${(hue + 30) % 360} 45% 28% / .55)"/></svg>`;
    return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

function image(id: string, hue: number): Media {
    const url = picture(hue);
    return {
        id,
        kind: 'image',
        mime: 'image/svg+xml',
        size: 2048,
        width: 1200,
        height: 800,
        state: 'ready',
        original_name: 'sample.svg',
        duration_ms: null,
        url,
        download_url: url,
        variants: { thumb: { url, width: 240, height: 160 }, medium: { url, width: 600, height: 400 }, large: { url, width: 1200, height: 800 } },
    };
}

const PEOPLE: [string, string, string][] = [
    ['Alex Rivera', 'alex', 'Product designer. Coffee, cycling and type.'],
    ['Sam Lee', 'sam', 'Writes about cities and the people in them.'],
    ['Jordan Kim', 'jordan', 'Organizer of the Saturday photo walks.'],
    ['Priya Shah', 'priya', 'Engineer, gardener, occasional baker.'],
];

const people: Profile[] = PEOPLE.map(([display_name, handle, about], i) => ({
    id: `9000000${i + 1}`,
    kind: 'person',
    handle,
    display_name,
    about,
    status: 'active',
    avatar: picture(200 + i * 40, 200, 200),
    cover: null,
    created_at: at(400 - i * 30),
    featured: i === 0,
    visible_to: 'public',
    restricted: false,
}));
const person = (i: number): Profile => people[i % people.length]!;

const TITLES = [
    'Welcome to the community',
    'Ten small things that make a neighbourhood friendly',
    'Our first meetup: notes and photos',
    'What are you reading this month?',
];
const TEXTS = [
    'A few words about what this place is for, and how to get the most out of it.',
    'From benches to bakeries: what people told us makes a street feel like home.',
    'Thanks to everyone who came. Here is what we talked about, and what comes next.',
    'Share a book you loved recently and say why. Fiction, essays, anything goes.',
];

const viewer = { reaction: null, favorited: false, can_react: true, can_comment: true, can_edit: false, can_delete: false };

function page<T>(items: T[]) {
    return { items, next_cursor: null };
}

function activity(i: number): Schema<'Activity'> {
    return {
        id: `9100000${i + 1}`,
        verb: 'posted',
        owner_id: null,
        viewer: null,
        actor: person(i),
        object: {
            id: `9200000${i + 1}`,
            kind: 'feed_post',
            author: person(i),
            anonymous: false,
            audience: 'public',
            card: { title: i % 2 ? TITLES[i % TITLES.length]! : null, text: TEXTS[i % TEXTS.length]!, body_html: null },
            media: i % 3 === 0 ? [image(`9300000${i + 1}`, 30 + i * 70)] : [],
            links: [],
            stats: { comments: 3 + i, reactions: 12 + i * 4, reposts: i, views: 140 + i * 37 },
            context_id: null,
            poll: null,
            published_at: at(i),
            viewer,
        },
        pinned: false,
        sticky: false,
        promoted: false,
        created_at: at(i),
        // Samples aren't real entities, so the change stream never holds them.
        version: '',
    };
}

function post(i: number): Schema<'Post'> {
    return {
        id: `9400000${i + 1}`,
        title: TITLES[i % TITLES.length]!,
        summary: TEXTS[i % TEXTS.length]!,
        body_html: `<p>${TEXTS[i % TEXTS.length]}</p><p>This is sample text in Studio's preview. Real posts appear here once people write them.</p>`,
        author: person(i),
        anonymous: false,
        audience: 'public',
        context_id: null,
        category: null,
        poll: null,
        viewer: null,
        publish_at: null,
        state: 'published',
        moderation: 'approved',
        cover: image(`9410000${i + 1}`, 20 + i * 60),
        media: [],
        links: [],
        reading_minutes: 2 + i,
        comments_enabled: true,
        featured: i === 0,
        stats: { comments: 4 + i, reactions: 18 + i * 3, views: 220 + i * 41 },
        revision: 1,
        published_at: at(i + 1),
        created_at: at(i + 1),
        updated_at: at(i + 1),
    };
}

function discussion(i: number): Schema<'Discussion'> {
    return {
        id: `9500000${i + 1}`,
        title: ['How do you plan your week?', 'Ideas for the next meetup', 'Favourite tools for note taking', 'Introduce yourself'][i % 4]!,
        excerpt: TEXTS[(i + 1) % TEXTS.length]!,
        body_html: `<p>${TEXTS[(i + 1) % TEXTS.length]}</p>`,
        author: person(i + 1),
        audience: 'public',
        context_id: null,
        category: null,
        answer_id: null,
        poll: null,
        viewer: null,
        pinned: i === 0,
        locked: false,
        resolvable: false,
        resolved: false,
        featured: false,
        stats: { replies: 6 + i * 2, reactions: 5 + i, views: 90 + i * 23 },
        links: [],
        last_reply: { id: `9510000${i + 1}`, author: person(i + 2) },
        last_activity_at: at(i * 0.3),
        created_at: at(i + 2),
        updated_at: at(i * 0.3),
    };
}

function group(i: number): Schema<'Group'> {
    return {
        id: `9600000${i + 1}`,
        handle: ['photowalks', 'readers', 'gardeners', 'builders'][i % 4]!,
        display_name: ['Photo walks', 'Readers’ club', 'Community gardeners', 'Makers and builders'][i % 4]!,
        about: 'A group where members share and plan together. This is a sample.',
        featured: i === 0,
        visibility: 'public',
        join_policy: 'open',
        post_policy: 'members',
        member_count: 120 + i * 37,
        created_at: at(200 + i * 10),
        viewer: null,
    };
}

function fileItem(i: number, kind: 'photo' | 'video' | 'file'): Schema<'FileItem'> {
    const media = image(`9700000${i + 1}`, 10 + i * 55);
    return {
        id: `9710000${i + 1}`,
        kind,
        title: kind === 'file' ? ['Meeting notes.pdf', 'Season schedule.pdf', 'Route map.pdf', 'Budget.xlsx'][i % 4]! : ['Morning light', 'At the market', 'Old bridge', 'Rooftops'][i % 4]!,
        excerpt: '',
        text_html: null,
        embed_url: null,
        album_id: null,
        context_id: null,
        viewer: null,
        media: kind === 'file' ? { ...media, kind: 'file', mime: 'application/pdf', original_name: 'sample.pdf' } : media,
        author: person(i),
        audience: 'public',
        state: 'published',
        moderation: 'approved',
        links: [],
        comments_enabled: true,
        featured: false,
        stats: { comments: i, reactions: 7 + i * 2, views: 60 + i * 15 },
        published_at: at(i + 1),
        created_at: at(i + 1),
        updated_at: at(i + 1),
    };
}

function album(i: number): Schema<'Album'> {
    return {
        id: `9800000${i + 1}`,
        title: ['Spring walk', 'Harbour at dusk', 'Workshop day', 'Garden open day'][i % 4]!,
        excerpt: 'A few pictures from the day.',
        text_html: null,
        context_id: null,
        viewer: null,
        preview: [0, 1, 2, 3].map((n) => image(`9810000${i}${n}`, (i * 90 + n * 25) % 360)),
        author: person(i),
        audience: 'public',
        state: 'published',
        moderation: 'approved',
        links: [],
        comments_enabled: true,
        featured: false,
        stats: { items: 12 + i * 5, comments: 2 + i, reactions: 9 + i * 3, views: 80 + i * 20 },
        published_at: at(i + 3),
        created_at: at(i + 3),
        updated_at: at(i + 3),
    };
}

function comment(i: number): Schema<'Comment'> {
    return {
        id: `9900000${i + 1}`,
        target_id: '94000001',
        parent_id: null,
        edited_at: null,
        viewer: null,
        depth: 0,
        author: person(i + 1),
        body: ['Great write-up, thank you!', 'I’d love to join the next one.', 'This matches what we saw on our street too.'][i % 3]!,
        replies: i === 0 ? 2 : 0,
        pinned: false,
        created_at: at(i * 0.2),
    };
}

const SAMPLES: Partial<{ [K in BlockKind]: () => BlockData[K] }> = {
    'timeline.for_you': () => page([0, 1, 2].map(activity)),
    'timeline.home': () => page([0, 1, 2].map(activity)),
    'timeline.public': () => page([0, 1, 2].map(activity)),
    'timeline.hot': () => page([0, 1, 2].map(activity)),
    'timeline.profile': () => page([0, 1].map(activity)),
    'timeline.feed_post': () => activity(0),
    'posts.list': () => page([0, 1, 2].map(post)),
    'posts.view': () => post(0),
    'discussions.list': () => page([0, 1, 2, 3].map(discussion)),
    'discussions.view': () => discussion(0),
    'discussions.categories': () => [
        { id: '95900001', parent_id: null, visible_to: null, icon: null, slug: 'general', name: 'General', description: 'Anything that doesn’t fit elsewhere.', position: 0, count: 24, count_more: false },
        { id: '95900002', parent_id: null, visible_to: null, icon: null, slug: 'events', name: 'Events', description: 'Meetups and plans.', position: 1, count: 99, count_more: true },
        { id: '95900003', parent_id: null, visible_to: null, icon: null, slug: 'help', name: 'Help', description: 'Questions about the site.', position: 2, count: 7, count_more: false },
    ],
    'discussions.participants': () => [0, 1, 2].map((i) => ({ profile: person(i), replies: 5 - i })),
    'groups.list': () => page([0, 1, 2].map(group)),
    'groups.view': () => group(0),
    'identity.profile': () => person(0),
    'fields.profile_info': () => ({
        profile_id: person(0).id,
        fields: [
            { name: 'gender', label_key: 'form.fields.gender', value: { type: 'select', value: '2' }, choice_keys: ['list.Sex.2'], audience: null },
            { name: 'birthday', label_key: 'form.fields.birthday', value: { type: 'date', value: '1990-04-05' }, audience: null },
        ],
    }),
    'photos.list': () => page([0, 1, 2, 3].map((i) => fileItem(i, 'photo'))),
    'photos.view': () => fileItem(0, 'photo'),
    'videos.list': () => page([0, 1, 2].map((i) => fileItem(i, 'video'))),
    'videos.view': () => fileItem(0, 'video'),
    'files.list': () => page([0, 1, 2].map((i) => fileItem(i, 'file'))),
    'files.view': () => fileItem(0, 'file'),
    'albums.list': () => page([0, 1, 2].map(album)),
    'albums.view': () => album(0),
    'albums.items': () => page([0, 1, 2, 3].map((i) => fileItem(i, 'photo'))),
    'social.comments': () => page([0, 1, 2].map(comment)),
};

/** A block's preview state, which only the preview sets. */
export type PreviewInfo = { sample: boolean };
export type PreviewBlock = ResolvedBlock & { preview?: PreviewInfo };

function isEmpty(data: unknown): boolean {
    if (data == null) return true;
    if (Array.isArray(data)) return data.length === 0;
    if (typeof data === 'object' && Array.isArray((data as { items?: unknown[] }).items)) {
        return (data as { items: unknown[] }).items.length === 0;
    }
    // A profile's information with no fields to show.
    if (typeof data === 'object' && Array.isArray((data as { fields?: unknown[] }).fields)) {
        return (data as { fields: unknown[] }).fields.length === 0;
    }
    return false;
}

/**
 * The page with every block marked for the preview, and samples in blocks
 * that have nothing to show: an empty list, or a view that failed because
 * the preview has no item for it.
 */
export function withSamples(page: ResolvedPage): ResolvedPage {
    return {
        ...page,
        cells: page.cells.map((cell) => ({
            ...cell,
            blocks: cell.blocks.map((block): PreviewBlock => {
                const make = SAMPLES[block.kind as BlockKind] as (() => unknown) | undefined;
                if (make && (block.error || isEmpty(block.data))) {
                    return {
                        ...block,
                        error: null,
                        data: make() as ResolvedBlock['data'],
                        // A key of its own, so the list never asks the server for more.
                        endpoint: `/api/v1/__sample/${block.kind}/${block.id}`,
                        paged: false,
                        preview: { sample: true },
                        // The block's kind and its sample's data go together by SAMPLES' own type.
                    } as PreviewBlock;
                }
                return { ...block, preview: { sample: false } };
            }),
        })),
    };
}
