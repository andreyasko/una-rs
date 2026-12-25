// What a member's writes do to what is shown before the server answers, and
// how it is taken back (src/social/state.ts), in Node (type stripping).
//
// - Reactions, votes, favorites and reposts change the counts at once; the
//   server's summary replaces them; a refusal puts back what was there.
// - One write at a time: a press meanwhile is shown, waits, and is sent when
//   the first settles, the last one about the same thing only.
// - The page's newer copy of an item changes only what is new in it.
// - A comment being sent is in the thread at once; the answer takes its
//   place, a refusal takes it out, and a page read again while it is on its
//   way doesn't show it twice.
//
//   node scripts/test-social.mjs

import { readFileSync } from 'node:fs';

const s = await import('../src/social/state.ts');

let failed = 0;
function expect(name, ok, observed) {
    if (!ok) failed += 1;
    console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}${ok ? '' : `: ${JSON.stringify(observed)}`}`);
}

const base = { comments: 2, reactions: 3, counts: { like: 2, love: 1 }, reposts: 0, score: 4, reaction: null, vote: null, favorited: false, reposted: false };

// ---------- Reactions ----------
let r = s.react(base, 'like');
expect('a reaction counts at once', r.reactions === 4 && r.counts.like === 3 && r.reaction === 'like', r);
r = s.react(r, 'love');
expect('another kind replaces it: one reaction a viewer', r.reactions === 4 && r.counts.like === 2 && r.counts.love === 2 && r.reaction === 'love', r);
r = s.react(r, null);
expect('taking it away gives the counts back', r.reactions === 3 && r.counts.love === 1 && r.reaction === null, r);
expect('a kind with no reactions left isn’t listed', !('love' in s.react(s.react({ ...base, counts: { like: 2 } }, 'love'), null).counts));
expect('the same reaction again changes nothing', s.react(s.react(base, 'like'), 'like').reactions === 4);
expect('a count never goes below nothing', s.react({ ...base, reactions: 0, counts: {}, reaction: 'like' }, null).reactions === 0);
expect('without counts by kind only the total moves', s.react({ ...base, counts: null }, 'like').counts === null && s.react({ ...base, counts: null }, 'like').reactions === 4);
expect('what was shown is never changed in place', base.reactions === 3 && base.counts.like === 2 && base.reaction === null);

// ---------- Votes, favorites, reposts ----------
expect('a vote up, then down, then none', s.vote(base, 1).score === 5 && s.vote(s.vote(base, 1), -1).score === 3 && s.vote(s.vote(base, 1), null).score === 4);
expect('a score not yet known stays unknown', s.vote({ ...base, score: null }, 1).score === null && s.vote({ ...base, score: null }, 1).vote === 1);
expect('a favorite is a mark', s.favorite(base, true).favorited && !s.favorite(s.favorite(base, true), false).favorited);
expect('a repost counts, and its undoing', s.repost(base, true).reposts === 1 && s.repost(s.repost(base, true), false).reposts === 0 && s.repost(base, false).reposts === 0);

// ---------- The server's answer ----------
const summary = { stats: { comments: 5, reactions: 9, reposts: 2, score: 7, reaction_counts: { like: 9 } }, mine: { reaction: 'like', vote: 1, favorite: true } };
const after = s.settled(s.react(base, 'like'), summary);
expect('the counts are the server’s once it answers', after.reactions === 9 && after.counts.like === 9 && after.comments === 5 && after.score === 7 && after.reaction === 'like' && after.vote === 1 && after.favorited, after);
expect('a guest’s summary leaves the marks alone', s.settled({ ...base, reaction: 'wow' }, { stats: summary.stats, mine: null }).reaction === 'wow');

// ---------- Optimistic, with rollback ----------
function cell(value) {
    const seen = [value];
    return { get: () => value, set: (v) => (seen.push(v), (value = v)), seen };
}
{
    const c = cell(base);
    let shownMeanwhile;
    await s.attempt(c, (now) => s.react(now, 'like'), async () => {
        shownMeanwhile = c.get().reactions;
        return (now) => s.settled(now, summary);
    });
    expect('a write shows at once, then as the server says', shownMeanwhile === 4 && c.get().reactions === 9, c.seen.map((x) => x.reactions));
}
{
    const c = cell(base);
    let thrown;
    let shownMeanwhile;
    await s
        .attempt(c, (now) => s.react(now, 'like'), async () => {
            shownMeanwhile = c.get().reaction;
            throw new Error('refused');
        })
        .catch((e) => (thrown = e));
    expect('a refused write is taken back, and the refusal handed on', shownMeanwhile === 'like' && c.get() === base && thrown?.message === 'refused', c.get());
}
{
    const c = cell(base);
    await s.attempt(c, (now) => s.favorite(now, true), async () => {});
    expect('a write with nothing to say keeps what was shown', c.get().favorited === true);
}

// ---------- One write at a time ----------
/** A bar as actions.tsx makes one: what is stored, with what waits shown over it, and writes answered by hand. */
function bar(value) {
    const state = cell(value);
    const b = { sent: [], refusals: [], busy: [], waiting: [], told: [] };
    const press = s.inTurn(state, { waiting: (w) => (b.waiting = w), busy: (on) => b.busy.push(on), refused: (e) => b.refusals.push(e.message) });
    b.stored = state.get;
    b.shown = () => b.waiting.reduce((now, p) => p.next(now), state.get());
    b.press = (what, name, next) =>
        press({ what, next, done: (now) => b.told.push([name, now.reaction, now.vote]), write: () => new Promise((resolve, reject) => b.sent.push({ name, resolve, reject: (m) => reject(new Error(m)) })) });
    b.names = () => b.sent.map((x) => x.name).join();
    return b;
}
const ticks = () => new Promise((r) => setTimeout(r));
/** The server's word after a reaction: `kind` is the viewer's, one of `n`. */
const says = (kind, n) => (now) => s.settled(now, { stats: { ...summary.stats, reactions: n, reaction_counts: { [kind]: n } }, mine: { reaction: kind, vote: null, favorite: false } });
{
    const b = bar(base);
    const all = b.press('reaction', 'like', (x) => s.react(x, 'like'));
    void b.press('reaction', 'love', (x) => s.react(x, 'love'));
    void b.press('reaction', 'wow', (x) => s.react(x, 'wow'));
    expect('a reaction picked while one is on its way shows at once, and isn’t sent yet', b.shown().reaction === 'wow' && b.shown().reactions === 4 && b.names() === 'like', [b.shown(), b.names()]);
    b.sent[0].resolve(says('like', 9));
    await ticks();
    expect('the first settled, the last one wanted is sent and the one between never is', b.names() === 'like,wow' && b.shown().reaction === 'wow' && b.shown().reactions === 9 && b.waiting.length === 0, [b.names(), b.shown()]);
    expect('the bar is busy throughout, once', b.busy.join() === 'true', b.busy);
    b.sent[1].resolve(says('wow', 9));
    await all;
    expect('and is done when the last is', b.busy.join() === 'true,false' && b.stored().reaction === 'wow' && b.told.map((x) => x[0]).join() === 'like,wow', [b.busy, b.stored(), b.told]);
}
{
    const b = bar(base);
    const all = b.press('reaction', 'like', (x) => s.react(x, 'like'));
    void b.press('vote', 'up', (x) => s.vote(x, 1));
    void b.press('reaction', 'love', (x) => s.react(x, 'love'));
    expect('a vote and a reaction each wait: neither takes the other’s place', b.shown().vote === 1 && b.shown().reaction === 'love');
    b.sent[0].reject('refused');
    await ticks();
    expect('a refusal is said and taken back, and what waited still shows and goes', b.refusals.join() === 'refused' && b.stored().reaction === null && b.shown().reaction === 'love' && b.names() === 'like,up', [b.refusals, b.stored(), b.names()]);
    b.sent[1].resolve();
    await ticks();
    b.sent[2].resolve();
    await all;
    expect('what is told after each is what is then shown', JSON.stringify(b.told) === JSON.stringify([['up', null, 1], ['love', 'love', 1]]) && b.stored().score === 5, b.told);
    const again = b.press('reaction', 'none', (x) => s.react(x, null));
    expect('a later press is written at once', b.names() === 'like,up,love,none');
    b.sent[3].resolve();
    await again;
}

// ---------- The page's newer copy ----------
{
    const copy = { comments: 2, reactions: 3, reposts: 0, score: 4, reaction: null, vote: null, favorited: false, reposted: false };
    const mine = s.vote(s.react(base, 'like'), 1);
    const voted = s.caughtUp(mine, copy, { ...copy, score: 5, vote: 1 });
    expect('a copy that heard of the vote alone leaves the reaction made here', voted.reaction === 'like' && voted.reactions === 4 && voted.score === 5 && voted.vote === 1 && voted.counts === mine.counts, voted);
    const others = s.caughtUp(base, copy, { ...copy, score: 9, reactions: 6 });
    expect('others’ votes and reactions are followed; by kind isn’t known then', others.score === 9 && others.reactions === 6 && others.counts === null, others);
    expect('what a copy doesn’t say stays', s.caughtUp(base, copy, { ...copy, comments: undefined, score: undefined }).score === 4 && s.caughtUp(base, copy, { ...copy, comments: undefined }).comments === 2);
}

// ---------- A thread ----------
const c = (id, body = id, replies = 0) => ({ id, body, replies });
let t = s.appended(s.emptyThread(), { items: [c('1'), c('2')], next_cursor: 'p2' }, null);
expect('the first page', t.entries.length === 2 && t.next === 'p2' && t.last === null);
t = s.appended(t, { items: [c('2'), c('3')], next_cursor: null }, 'p2');
expect('the next page is appended once, and remembers how it was asked for', t.entries.map((e) => e.comment.id).join() === '1,2,3' && t.next === null && t.last === 'p2');

let sending = s.sending(t, 'tmp-1', c('tmp-1', 'mine'));
expect('a comment being sent is last, and marked', sending.entries.at(-1).pending && sending.entries.at(-1).comment.body === 'mine' && sending.entries.length === 4);
expect('the answer takes its place', (() => {
    const done = s.sent(sending, 'tmp-1', c('4', 'mine'));
    return done.entries.length === 4 && done.entries.at(-1).comment.id === '4' && !done.entries.at(-1).pending && done.entries.at(-1).key === 'tmp-1';
})());
expect('a refusal takes it out again', s.unsent(sending, 'tmp-1').entries.map((e) => e.comment.id).join() === '1,2,3');

// Another's comment, and the viewer's own, read by a refresh while the viewer's is still on its way.
let { thread: m, fresh } = s.merged(sending, { items: [c('2', 'edited', 1), c('3'), c('4', 'mine'), c('5', 'theirs')], next_cursor: null });
expect('a page read again says who is new, and brings edits', fresh.map((x) => x.id).join() === '4,5' && m.entries.find((e) => e.comment.id === '2').comment.body === 'edited' && m.entries.find((e) => e.comment.id === '2').comment.replies === 1);
expect('nothing moves until the new ones are shown', m.entries.map((e) => e.comment.id).join() === '1,2,3,tmp-1');
m = s.shown(m, fresh);
expect('new comments go before the one being sent', m.entries.map((e) => e.comment.id).join() === '1,2,3,4,5,tmp-1');
m = s.sent(m, 'tmp-1', c('4', 'mine'));
expect('the viewer’s own, already read, isn’t shown twice', m.entries.map((e) => e.comment.id).join() === '1,2,3,4,5' && m.entries.every((e) => !e.pending));
expect('showing the same ones again adds nothing', s.shown(m, fresh).entries.length === 5);
expect('a page read again with more behind it offers the rest', s.merged(t, { items: [c('3')], next_cursor: 'p3' }).thread.next === 'p3');
expect('a page not yet read keeps its cursor', s.merged({ ...t, next: 'p9' }, { items: [], next_cursor: null }).thread.next === 'p9');

expect('an edit replaces the comment where it is', s.replaced(t, c('2', 'new words')).entries[1].comment.body === 'new words' && s.replaced(t, c('2', 'x')).entries.length === 3);
expect('a deleted comment leaves', s.removed(t, '2').entries.map((e) => e.comment.id).join() === '1,3');

// ---------- A comment named by the address ----------
expect('#comment-12 names a comment, #comment-12-in-7 a reply to 7', JSON.stringify([s.commentAt('#comment-12'), s.commentAt('#comment-12-in-7')]) === JSON.stringify([{ id: '12', parent: null }, { id: '12', parent: '7' }]));
expect('anything else names none', ['#comments', '#comment-', '#comment-1a', '#comment-1-in-', 'comment-1', ''].every((h) => s.commentAt(h) === null));

// ---------- Polls ----------
const poll = (viewer, results_visible = true) => ({ results_visible, viewer });
expect('one who may vote and hasn’t sees the answers to choose from', s.pollMode(poll({ voted: null, can_vote: true }), false) === 'vote');
expect('asked, the results first, where the poll shows them to everyone', s.pollMode(poll({ voted: null, can_vote: true }), true) === 'results');
expect('but not where it hides them until one votes', s.pollMode(poll({ voted: null, can_vote: true }, false), true) === 'vote');
expect('having voted, or not allowed to, the results: a vote is final', s.pollMode(poll({ voted: '3', can_vote: false }), false) === 'results' && s.pollMode(poll({ voted: null, can_vote: false }), false) === 'results' && s.pollMode(poll(null), false) === 'results');
const mine = { ...poll({ voted: '3', can_vote: false }), voters: 2 };
const stale = { ...poll({ voted: null, can_vote: true }), voters: 1 };
const later = { ...poll({ voted: '3', can_vote: false }), voters: 5 };
expect('a copy from before the viewer’s vote doesn’t undo it', s.followed(mine, stale) === mine);
expect('a newer copy is taken', s.followed(mine, later) === later && s.followed(stale, later) === later);

// ---------- Who reacted ----------
const tabs = s.tabsOf(5, { love: 1, like: 3, clap: 1, wow: 0 }, ['like', 'love', 'wow']);
expect('tabs: all, then each kind with reactions in the site’s order, then others', JSON.stringify(tabs) === JSON.stringify([{ kind: null, count: 5 }, { kind: 'like', count: 3 }, { kind: 'love', count: 1 }, { kind: 'clap', count: 1 }]), tabs);
expect('counts not yet known: the one tab for all', JSON.stringify(s.tabsOf(2, null, ['like'])) === JSON.stringify([{ kind: null, count: 2 }]));

// ---------- A comment deleted while replies hang under it ----------
const kept = s.placeholder({ id: '1', author: { id: '9' }, body: 'Words', replies: 2, edited_at: 'x', viewer: { can_edit: true, can_delete: true, can_comment: true } });
expect('it keeps its place and its replies, with no words, no author and nothing left to edit or delete', kept.deleted && kept.author === null && kept.body === '' && kept.edited_at === null && kept.replies === 2 && !kept.viewer.can_edit && !kept.viewer.can_delete && kept.viewer.can_comment, kept);

// ---------- Words ----------
// One question for a photo, an album, an event and a post (ask.tsx): it names none of them.
for (const [language, kind] of [['en', /post/i], ['ru', /запис|публикац/i]]) {
    const words = JSON.parse(readFileSync(new URL(`../../crates/una-web/i18n/${language}.json`, import.meta.url), 'utf8'));
    const asked = (words.messages ?? words)['web.social.delete.item'];
    expect(`the question before an item is deleted names no kind of it (${language})`, !!asked && !kind.test(asked), asked);
}

console.log(failed ? `\n${failed} failed` : '\nall passed');
process.exit(failed ? 1 : 0);
