// Pure unit tests for Card Consolidation primitives & Desktop/Mobile Sticky Header state:
// - `stepShyBar` (frame/sticky.ts): desktop fixed vs <1024px shy scroll-hide hysteresis & focus guard
// - `vote` / `settled` (social/state.ts): optimistic bx_score upvote/downvote/clear transitions
// - `fromActivity` / `fromBlock` (member/model.ts): score & viewer.vote extraction without N+1 GETs
//
//   node --experimental-transform-types scripts/test-cards.mjs

import assert from 'node:assert/strict';

let passed = 0;
function test(name, run) {
    run();
    passed++;
    console.log(`PASS  ${name}`);
}

const { registerHooks } = await import('node:module');
registerHooks({
    resolve(specifier, context, next) {
        try {
            return next(specifier, context);
        } catch (e) {
            if (specifier.startsWith('.') && !/\.[a-z]+$/.test(specifier)) return next(`${specifier}.ts`, context);
            throw e;
        }
    },
});

const store = new Map();
globalThis.localStorage = {
    getItem: (k) => (store.has(k) ? store.get(k) : null),
    setItem: (k, v) => { store.set(k, String(v)); },
    removeItem: (k) => { store.delete(k); },
};
const dataset = {};
globalThis.document = { documentElement: { dataset } };

const { stepShyBar } = await import('../src/frame/sticky.ts');
const { settled, vote } = await import('../src/social/state.ts');
const { fromActivity, fromBlock } = await import('../src/member/model.ts');
const { density, readDensity, setDensity, syncDensityFromStorage } = await import('../src/app/theme.ts');
const { compactThumb, feedDensity, setFeedDensity, syncFeedDensityFromStorage } = await import('../src/member/feed-density.ts');

test('stepShyBar keeps bar fixed and visible at desktop >= 1024px', () => {
    const s = stepShyBar({ hidden: true, lastY: 100 }, 400, 64, true);
    assert.deepEqual(s, { hidden: false, lastY: 400 });
});

test('stepShyBar hides below 1024px after scrolling down past threshold and reveals on upward scroll', () => {
    const still = stepShyBar({ hidden: false, lastY: 20 }, 50, 64, false);
    assert.equal(still.hidden, false, 'does not hide before clearing bar height');

    const hid = stepShyBar(still, 120, 64, false);
    assert.equal(hid.hidden, true);

    const jitter = stepShyBar(hid, 118, 64, false);
    assert.equal(jitter.hidden, true, 'small upward delta preserves hidden state');

    const shown = stepShyBar(jitter, 100, 64, false);
    assert.equal(shown.hidden, false);
});

test('stepShyBar clamps negative overscroll and reveals near top', () => {
    const clamped = stepShyBar({ hidden: true, lastY: 50 }, -10, 64, false);
    assert.deepEqual(clamped, { hidden: false, lastY: 0 });

    const top = stepShyBar({ hidden: true, lastY: 90 }, 8, 64, false);
    assert.deepEqual(top, { hidden: false, lastY: 8 });
});

test('social vote state transitions compute optimistic bx_score delta accurately', () => {
    const base = { comments: 3, reactions: 4, counts: null, reposts: 1, score: 10, reaction: null, vote: null, favorited: false, reposted: false };
    const up = vote(base, 1);
    assert.equal(up.score, 11);
    assert.equal(up.vote, 1);

    const flipDown = vote(up, -1);
    assert.equal(flipDown.score, 9);
    assert.equal(flipDown.vote, -1);

    const cleared = vote(flipDown, null);
    assert.equal(cleared.score, 10);
    assert.equal(cleared.vote, null);

    const sync = settled(cleared, { stats: { comments: 4, reactions: 4, reaction_counts: null, reposts: 1, score: 12 }, mine: { reaction: null, vote: 1, favorite: true } });
    assert.equal(sync.score, 12);
    assert.equal(sync.vote, 1);
    assert.equal(sync.favorited, true);
});

test('member model maps stats.score and viewer.vote from discussion & timeline DTOs', () => {
    const disc = fromBlock('discussions.view', {
        id: 'd1',
        title: 'Design thread',
        body_html: '<p>Body</p>',
        author: null,
        anonymous: false,
        audience: 'public',
        stats: { replies: 4, participants: 2, score: 25 },
        viewer: { vote: -1, reaction: null, favorited: false, can_react: true, can_comment: true, can_edit: false, can_delete: false },
        created_at: '2026-12-01T00:00:00Z',
    });
    assert.equal(disc.counts.score, 25);
    assert.equal(disc.mine.vote, -1);

    const act = fromActivity({
        id: 'a1',
        verb: 'posted',
        actor: null,
        owner_id: 'u1',
        context_id: null,
        created_at: '2026-12-01T00:00:00Z',
        version: '1',
        object: {
            id: 'p1',
            kind: 'post',
            author: null,
            anonymous: false,
            audience: 'public',
            card: { title: 'Post', text: 'Excerpt', body_html: null },
            media: [],
            poll: null,
            links: [],
            stats: { comments: 1, reactions: 2, reposts: 0, views: 10, score: 7 },
            published_at: '2026-12-01T00:00:00Z',
            viewer: { reaction: null, vote: 1, favorited: false, can_react: true, can_comment: true, can_edit: false, can_delete: false },
        },
    });
    assert.equal(act.counts.score, 7);
    assert.equal(act.mine.vote, 1);
});

test('bx-density persists compact/default, reads legacy una.density fallback, and syncs storage', () => {
    store.clear();
    delete dataset.density;
    assert.equal(readDensity(), 'standard');

    setDensity('compact');
    assert.equal(store.get('bx-density'), 'compact');
    assert.equal(dataset.density, 'compact');
    assert.equal(density(), 'compact');

    setDensity('standard');
    assert.equal(store.get('bx-density'), 'default');
    assert.equal(dataset.density, undefined);
    assert.equal(density(), 'standard');

    store.set('bx-density', 'compact');
    syncDensityFromStorage();
    assert.equal(density(), 'compact');
    assert.equal(dataset.density, 'compact');

    store.clear();
    store.set('una.density', 'compact');
    syncDensityFromStorage();
    assert.equal(density(), 'compact');

    store.set('bx-density', 'default');
    syncDensityFromStorage();
    assert.equal(density(), 'standard');
    assert.equal(dataset.density, undefined);
});

test('bx-tl-feed-unit keeps the main feed as cards or a list, and a row takes its picture from the first image or link', () => {
    store.clear();
    assert.equal(feedDensity(), 'full');

    setFeedDensity('compact');
    assert.equal(store.get('bx-tl-feed-unit'), 'compact');
    assert.equal(feedDensity(), 'compact');

    setFeedDensity('full');
    assert.equal(store.get('bx-tl-feed-unit'), 'default');
    assert.equal(feedDensity(), 'full');

    store.set('bx-tl-feed-unit', 'compact');
    syncFeedDensityFromStorage();
    assert.equal(feedDensity(), 'compact');

    const imgThumb = compactThumb({
        id: '1', kind: 'post', title: 'T', author: null, anonymous: false, audience: 'public',
        at: '2026-12-08T00:00:00Z', body_html: null, text: 'Body',
        media: [{ id: 'm1', kind: 'image', url: '/orig.jpg', original_name: 'a.jpg', size: 100, mime_type: 'image/jpeg', width: 100, height: 100, variants: { thumb: { url: '/thumb.jpg', width: 64, height: 64 } } }],
        poll: null, links: [], counts: { reactions: 0, comments: 0, reposts: null, views: null, score: null },
        may: null, mine: { reaction: null, vote: null, favorited: false }, event: null, marks: [], whole: false,
    });
    assert.equal(imgThumb, '/thumb.jpg');

    const linkThumb = compactThumb({
        id: '2', kind: 'feed_post', title: '', author: null, anonymous: false, audience: 'public',
        at: '2026-12-08T00:00:00Z', body_html: null, text: 'Check this',
        media: [], poll: null,
        links: [{ url: 'https://example.com/a', host: 'example.com', title: 'Ex', description: null, site_name: null, image: { path: 'https://example.com/og.png', width: 200, height: 100 } }],
        counts: { reactions: 0, comments: 0, reposts: null, views: null, score: null },
        may: null, mine: { reaction: null, vote: null, favorited: false }, event: null, marks: [], whole: false,
    });
    assert.equal(linkThumb, 'https://example.com/og.png');
});

console.log(`${passed} cards tests passed`);
