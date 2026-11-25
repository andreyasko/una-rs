// The stage 5 spike's data (docs/stage5-spike.md): activities shaped like `getActivity`'s answer (openapi.json's
// Activity; web/scripts/test-member.mjs has the same fields), with signed media URLs and a few hundred characters of
// text, so an item weighs what a real one does. Written to web/spike/data/ by `node web/spike/fixture.mjs`:
//
// - page.json: the home feed's first 1,000 activities, as a page the API answered (`[{type, id, version, data}]`).
// - answer.json: a `POST /sync` answer to the holds of that page: 1,000 changes (950 activities as they are now,
//   50 tombstones) and 100 new entries at the top of `home`, with a cursor and the unread badge.
import { mkdirSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const BASE = 7_300_000_000_000_000n;
const hex = (n, len) => (BigInt(n) * 2654435761n).toString(16).padStart(len, '0').slice(-len);
const sig = (n) => hex(n, 16).repeat(4);
const words = 'the quick brown fox jumps over a lazy dog while seven people watch from the window and talk about it'.split(' ');
const text = (n, len) => Array.from({ length: len }, (_, i) => words[(n * 7 + i * 3) % words.length]).join(' ');
const person = (n) => ({
    id: String(BASE + BigInt(n % 40)),
    kind: 'person',
    display_name: `Member ${n % 40}`,
    username: `member${n % 40}`,
    avatar: { id: String(BASE + 9_000n + BigInt(n % 40)), url: `https://media.example.test/m/${hex(n % 40, 12)}/avatar-96.webp?exp=1795000000&sig=${sig(n % 40)}`, width: 96, height: 96 },
});

export function activity(n, version = `v1-${hex(n, 20)}`) {
    const id = String(BASE + 100_000n + BigInt(n));
    const at = new Date(Date.UTC(2026, 10, 20, 10, 0, 0) - n * 60_000).toISOString();
    const author = person(n);
    return {
        id,
        verb: 'posted',
        actor: author,
        owner_id: author.id,
        pinned: false,
        sticky: false,
        promoted: false,
        viewer: { reposted: false },
        created_at: at,
        version,
        object: {
            id: String(BASE + 200_000n + BigInt(n)),
            kind: 'feed_post',
            author,
            anonymous: false,
            audience: n % 3 ? 'public' : 'friends',
            selected: false,
            context_id: null,
            card: { title: null, text: text(n, 40), body_html: `<p>${text(n, 40)}</p>` },
            media:
                n % 2
                    ? [{ id: String(BASE + 300_000n + BigInt(n)), kind: 'image', url: `https://media.example.test/m/${hex(n, 12)}/1080.webp?exp=1795000000&sig=${sig(n)}`, width: 1080, height: 720, blurhash: 'LEHV6nWB2yk8pyo0adR*.7kCMdnj' }]
                    : [],
            poll: null,
            links: [],
            stats: { comments: n % 7, reactions: n % 11, reposts: n % 3, views: 10 + n },
            published_at: at,
            viewer: { reaction: null, favorited: false, can_react: true, can_comment: true, can_edit: false, can_delete: false },
        },
    };
}

const change = (a) => ({ type: 'activity', id: a.id, version: a.version, data: a });

export function page(n = 1000) {
    return Array.from({ length: n }, (_, i) => change(activity(i + 100)));
}

export function answer(n = 1000, gone = 50, fresh = 100) {
    const changes = [];
    for (let i = 0; i < n; i++) {
        const a = activity(i + 100, `v2-${hex(i + 100, 20)}`);
        if (i % Math.round(n / gone) === 0) changes.push({ type: 'activity', id: a.id, gone: true });
        else {
            a.object.stats.reactions += 1;
            changes.push(change(a));
        }
    }
    // Newer than the page's head: smaller n is newer here, so these come from below 100.
    const entries = Array.from({ length: fresh }, (_, i) => change(activity(i)));
    return { cursor: 'eyJzIjoiNzMwMDAwMDAwIn0', changes, lists: { home: { entries, gap: false } }, badges: { notifications: 3 }, more: false, reset: false };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
    const dir = fileURLToPath(new URL('./data/', import.meta.url));
    mkdirSync(dir, { recursive: true });
    const p = JSON.stringify(page());
    const a = JSON.stringify(answer());
    writeFileSync(dir + 'page.json', p);
    writeFileSync(dir + 'answer.json', a);
    console.log(`page.json ${p.length} bytes (${Math.round(p.length / 1000)} a item); answer.json ${a.length} bytes`);
}
