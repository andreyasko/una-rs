// The notification views' logic (src/notifications/logic.ts), which Node runs as it is (type stripping):
//
// - every kind the API document's `Notification` union declares has an entry in `KINDS`, and words in the
//   English and the Russian catalog that render for one person, two and several, with the actor's name once;
// - a kind this build doesn't know is a plain line naming it;
// - a list takes changes without moving what is shown, keeps new ones aside, and is set against a fresh page;
// - what a read does to the count, and the settings' switches.
//
//   node scripts/test-notifications.mjs

import { readFileSync } from 'node:fs';
import { registerHooks } from 'node:module';

registerHooks({
    resolve(specifier, context, next) {
        if (/^\.\.?\//.test(specifier) && !/\.[cm]?[jt]sx?$/.test(specifier)) {
            try {
                return next(`${specifier}.ts`, context);
            } catch {
                // Not a .ts file: as it is.
            }
        }
        return next(specifier, context);
    },
});

const L = await import('../src/notifications/logic.ts');
const S = await import('../src/social/state.ts');
const { ICONS } = await import('../src/frame/icons.gen.ts');
const { MORE_ICONS } = await import('../src/frame/icons-more.gen.ts');
const { formatMessage } = await import('../src/app/message.ts');
const read = (path) => JSON.parse(readFileSync(new URL(path, import.meta.url), 'utf8'));
const openapi = read('../../openapi.json');
const catalogs = { en: {}, ru: {} };
// The app's own words and the ones it borrows from una-notify ("and 2 others").
for (const locale of ['en', 'ru']) {
    Object.assign(catalogs[locale], read(`../../crates/una-notify/i18n/${locale}.json`), read(`../../crates/una-social/i18n/${locale}.json`), read(`../../crates/una-web/i18n/${locale}.json`));
}

let failed = 0;
function expect(name, ok, observed) {
    if (!ok) failed += 1;
    console.log(`${ok ? 'ok  ' : 'FAIL'}  ${name}${ok ? '' : `: ${JSON.stringify(observed)}`}`);
}
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

const at = (minute) => `2026-11-22T10:${String(minute).padStart(2, '0')}:00Z`;
const actor = { id: '77', kind: 'person', display_name: 'Ana', avatar: null };
const DATA = {
    'groups.invited': { group_id: '5' },
    'groups.join_requested': { group_id: '5' },
    'groups.approved': { group_id: '5' },
    'discussions.reply': { comment_id: '9', title: 'Tea' },
    'social.comment': { comment_id: '9' },
    'social.reply': { comment_id: '9' },
    'social.reacted': { kind: 'like' },
    'timeline.reposted': { activity_id: '3' },
    'threads.reply': { channel_id: '6', thread_id: '40', message_id: '41' },
    'threads.started': { channel_id: '6', channel: 'news', message_id: '40' },
    'payments.charge_failed': { subscription_id: '8', title: 'Patron', amount: 999, currency: 'EUR' },
    'payments.renewal_ahead': { subscription_id: '8', title: 'Patron', amount: 999, currency: 'EUR', charges_at: at(0), first: false },
};
/** What the API says a notification is about, as the reader may see it now: a post with a comment on it. */
const ITEM = { id: '40', kind: 'post', path: '/posts/40', title: 'Tea in the garden', comment_id: '9', comment_parent_id: null };
const note = (id, kind = 'graph.followed', more = {}) => ({ id: String(id), kind, actor, actors: 1, object_id: '40', item: null, data: DATA[kind] ?? {}, read: false, created_at: at(0), updated_at: at(0), ...more });

// ---------- Kinds ----------
const declared = Object.keys(openapi.components.schemas.Notification.discriminator.mapping).sort();
expect('KINDS has an entry for every kind the API document declares, and no other', same(Object.keys(L.KINDS).sort(), declared), { kinds: Object.keys(L.KINDS).sort(), declared });

/** A row's sentence as list.tsx words it, in `locale`. */
function sentence(n, locale) {
    const messages = catalogs[locale];
    const t = (key, args) => formatMessage(messages[key], args, locale);
    const line = L.describe(n, (key) => messages[key] !== undefined);
    const group = L.who(n.actors);
    const people = group ? t(group.key, group.others === undefined ? { actor: L.NAME } : { actor: L.NAME, others: group.others }) : L.NAME;
    const text = t(line.key, { ...line.args, actor: people, ...Object.fromEntries(Object.entries(line.worded).map(([name, key]) => [name, t(key)])) });
    return { text, cut: L.around(text), line };
}
for (const locale of ['en', 'ru']) {
    const bad = [];
    for (const kind of declared) {
        if (catalogs[locale][`web.notifications.kind.${kind}`] === undefined) bad.push(`${kind}: no words`);
        for (const actors of [1, 2, 5]) {
            const { text, cut, line } = sentence(note(1, kind, { actors }), locale);
            const names = text.split(L.NAME).length - 1;
            // A kind worded with no actor ("You're now a member") has none; any other has the name once.
            const wants = catalogs[locale][line.key]?.includes('{actor}') ? 1 : 0;
            if (!line.known || names !== wants || /[{}]/.test(text) || (wants === 1 && !cut)) bad.push(`${kind} x${actors}: ${text}`);
        }
    }
    expect(`${locale}: every kind has words, which render for one person, two and several with the name once and no argument left`, bad.length === 0, bad);
}
expect('one person is the name alone; two and several are worded by una-notify\'s keys', same([L.who(1), L.who(2), L.who(5)], [null, { key: 'notify.email.actor_and_one' }, { key: 'notify.email.actor_and_others', others: 4 }]), [L.who(1), L.who(2), L.who(5)]);
const en5 = sentence(note(1, 'graph.followed', { actors: 5 }), 'en');
expect('en: "Ana and 4 others started following you", the name its own part', same(en5.cut, ['', ' and 4 others started following you']), en5);
const ru3 = sentence(note(1, 'social.comment', { actors: 3 }), 'ru');
expect('ru: Russian plural rules in "and N more"', same(ru3.cut, ['', ' и ещё 2 человека: новый комментарий к вашему контенту']), ru3);
const titled = sentence(note(1, 'discussions.reply'), 'en');
expect('a discussion reply names the discussion', titled.text === `${L.NAME} replied in Tea`, titled.text);

// A kind a newer server sends: a plain line naming it, by its module's own name for it when the catalog has one.
const has = (keys) => (key) => keys.includes(key);
const unknown = L.describe(note(1, 'polls.closed'), has([L.OTHER, 'web.notifications.kind.graph.followed']));
expect('an unknown kind is the plain line naming it, with no link', same(unknown, { key: L.OTHER, args: { kind: 'polls.closed' }, worded: {}, href: null, known: false, icon: 'bell' }), unknown);
const labelled = L.describe(note(1, 'polls.closed'), has([L.OTHER, 'polls.notification.closed.label']));
expect('and names it by its module\'s label when the catalog has one', labelled.worded.kind === 'polls.notification.closed.label', labelled);
const liked = sentence(note(1, 'social.reacted'), 'en');
expect('a reaction is named in the catalog\'s words', liked.text === `${L.NAME} reacted to your content: Like`, liked.text);
const custom = sentence(note(1, 'social.reacted', { data: { kind: 'clap' } }), 'ru');
expect('and one the catalog has no words for by the name the site gave it', custom.text === `${L.NAME}: новая реакция на ваш контент — clap`, custom.text);
const unworded = L.describe(note(1, 'graph.followed'), has([L.OTHER]));
expect('a known kind the catalog has no words for falls back the same way', unworded.key === L.OTHER && !unworded.known, unworded);
expect('labelKey: social.comment → social.notification.comment.label', L.labelKey('social.comment') === 'social.notification.comment.label', L.labelKey('social.comment'));

// ---------- Targets ----------
const all = () => true;
const href = (kind, more) => L.describe(note(1, kind, more), all).href;
expect('a follow, a friend request, an accepted one and a joined invitation lead to the person', ['graph.followed', 'graph.friend_requested', 'graph.befriended', 'invites.joined'].every((k) => href(k) === '/people/77'), href('graph.followed'));
const byOrganization = href('graph.followed', { actor: { ...actor, kind: 'organization' } });
expect('at the page of the actor’s type', byOrganization === '/organizations/77', byOrganization);
const byUnknown = href('graph.followed', { actor: { ...actor, kind: 'robot' } });
expect('and of a type the app doesn’t know at the old address, which una-rs redirects', byUnknown === '/profiles/77', byUnknown);
expect('with no actor there is nowhere to lead', href('graph.followed', { actor: null }) === null, href('graph.followed', { actor: null }));
expect('group notifications lead to the group', ['groups.invited', 'groups.join_requested', 'groups.approved'].every((k) => href(k) === '/groups/5'), href('groups.invited'));
const PAYMENT_KINDS = ['payments.charge_failed', 'payments.renewal_ahead'];
const site = { actor: null };
expect("the site's own notices of a subscription lead to the reader's payments, and name what it is", PAYMENT_KINDS.every((k) => href(k, site) === '/settings/payments' && sentence(note(1, k, site), 'en').text.includes('Patron') && sentence(note(1, k, site), 'en').cut === null), PAYMENT_KINDS.map((k) => sentence(note(1, k, site), 'en').text));
const signs = (n) => L.describe(n, all).icon;
expect('one with no person to show has an icon instead: a payment’s, the app’s bell for a kind it doesn’t know, a person’s for one who is gone', PAYMENT_KINDS.every((k) => signs(note(1, k, site)) === 'credit-card') && signs(note(1, 'polls.closed', site)) === 'bell' && signs(note(1, 'social.comment', site)) === 'user', [...PAYMENT_KINDS, 'polls.closed', 'social.comment'].map((k) => signs(note(1, k, site))));
expect('and each is in the app’s icon set', ['credit-card', 'bell', 'user'].every((name) => ICONS[name] ?? MORE_ICONS[name]), Object.keys({ ...ICONS, ...MORE_ICONS }).length);
const ITEM_KINDS = ['discussions.reply', 'social.comment', 'social.reply', 'social.reacted', 'social.mentioned', 'timeline.reposted'];
expect('one about an item leads to its page as the API names it, with the comment in view', ITEM_KINDS.every((k) => href(k, { item: ITEM }) === '/posts/40#comment-9'), href('social.comment', { item: ITEM }));
const reply = { ...ITEM, comment_id: '11', comment_parent_id: '9' };
expect('a reply is named with the comment it answers, for the thread to open', href('social.reply', { item: reply }) === '/posts/40#comment-11-in-9', href('social.reply', { item: reply }));
expect('one about no comment leads to the item alone', href('timeline.reposted', { item: { ...ITEM, comment_id: null } }) === '/posts/40', href('timeline.reposted', { item: { ...ITEM, comment_id: null } }));
expect('one about an item the reader may no longer see (no item) leads nowhere, a discussion reply too', ITEM_KINDS.every((k) => href(k) === null), ITEM_KINDS.map((k) => href(k)));
const hostile = ['//evil.example/x', '/\\evil.example', 'https://evil.example/', 'javascript:alert(1)', '/posts/40"><b>', ''];
expect("a path that isn't one on this site is no link", hostile.every((path) => href('social.comment', { item: { ...ITEM, path } }) === null), hostile.map((path) => href('social.comment', { item: { ...ITEM, path } })));
expect('the thread reads back the comment a link names (social/state.ts)', same(S.commentAt(L.anchor('11', '9')), { id: '11', parent: '9' }) && same(S.commentAt(L.anchor('9', null)), { id: '9', parent: null }) && S.commentAt('#comments') === null, S.commentAt(L.anchor('11', '9')));
expect('what the item is called is said under the sentence, but where the sentence names it', L.about(note(1, 'social.comment', { item: ITEM })) === 'Tea in the garden' && L.about(note(1, 'discussions.reply', { item: ITEM })) === null && L.about(note(1, 'social.comment')) === null, L.about(note(1, 'social.comment', { item: ITEM })));
const retitled = sentence(note(1, 'discussions.reply', { item: { ...ITEM, title: 'Coffee' } }), 'en');
const started = sentence(note(1, 'threads.started'), 'en');
expect('a thread started in a channel names the channel', started.text === `${L.NAME} started a thread in news`, started.text);
expect('a discussion reply names the discussion as the API names it now', retitled.text === `${L.NAME} replied in Coffee`, retitled.text);

// ---------- The list ----------
const ids = (list) => list.map((n) => n.id).join(',');
const shown = [note(3, 'graph.followed', { updated_at: at(30) }), note(2, 'social.comment', { updated_at: at(20) }), note(1, 'social.reacted', { updated_at: at(10) })];
const held = { shown, waiting: [], more: true };
expect('newest first, by time and then by id as a number', ids([note(9), note(10), note(8, 'graph.followed', { updated_at: at(5) })].sort(L.newerFirst)) === '8,10,9', ids([note(9), note(10), note(8, 'graph.followed', { updated_at: at(5) })].sort(L.newerFirst)));

// The server grouped another person into a shown row: it changes where it stands, though it is the newest now.
const grouped = L.take(held, [{ ...shown[2], actors: 2, updated_at: at(40) }]);
expect('a change to a shown row replaces it where it stands', ids(grouped.shown) === '3,2,1' && grouped.shown[2].actors === 2 && grouped.waiting.length === 0, { shown: ids(grouped.shown), waiting: ids(grouped.waiting) });
const arrived = L.take(held, [note(4, 'graph.followed', { updated_at: at(45) })]);
expect('a new unread one waits: nothing shown moves', ids(arrived.shown) === '3,2,1' && ids(arrived.waiting) === '4', arrived);
expect('the same one again (a round that repeats) is still one', ids(L.take(arrived, [note(4, 'graph.followed', { updated_at: at(46) })]).waiting) === '4', null);
expect('one that waited and was read elsewhere is no longer news', L.take(arrived, [note(4, 'graph.followed', { read: true })]).waiting.length === 0, null);
expect('a read one the list never showed is not its to show', same(L.take(held, [note(5, 'graph.followed', { read: true, updated_at: at(50) })]), held), null);
expect('one older than everything shown belongs to a page not loaded yet', L.take(held, [note(0, 'graph.followed', { updated_at: at(1) })]).waiting.length === 0, null);
expect('unless the list is whole', ids(L.take({ ...held, more: false }, [note(0, 'graph.followed', { updated_at: at(1) })]).waiting) === '0', null);
const revealed = L.reveal(L.take(arrived, [note(6, 'graph.followed', { updated_at: at(25) })]));
expect('asked for, what waited is shown in order', ids(revealed.shown) === '4,3,6,2,1' && revealed.waiting.length === 0, ids(revealed.shown));
expect('revealing nothing is the same list', L.reveal(held) === held, null);

// The first page again: 2 is gone (a block removed it), 7 is new, 1 is outside the page's span and stays.
const page = [note(7, 'graph.followed', { updated_at: at(50) }), { ...shown[0], read: true }, note(1.5, 'graph.followed', { updated_at: at(15), read: true })];
const set = L.reconcile(held, page, false);
expect('set against a fresh first page: a row it no longer has is gone, a new one waits, one past its span stays', ids(set.shown) === '3,1' && set.shown[0].read && ids(set.waiting) === '7', { shown: ids(set.shown), waiting: ids(set.waiting) });
expect('a whole list that came back empty empties the list', L.reconcile({ ...held, more: false }, [], true).shown.length === 0, null);
expect('a failed-looking empty page that is not the whole list removes nothing', ids(L.reconcile(held, [], false).shown) === '3,2,1', null);

// ---------- Read and the count ----------
const some = L.markRead(arrived, new Set(['3', '4']));
expect('marking some read marks those, shown or waiting, and no others', some.shown.map((n) => n.read).join() === 'true,false,false' && some.waiting[0].read, some);
expect('rows already read are the same objects, so they are not drawn again', L.markRead(some, new Set(['3'])).shown[0] === some.shown[0], null);
expect('marking all read marks every row', L.markRead(arrived, null).shown.every((n) => n.read), null);
expect('the unread ids of what is shown', same(L.unreadIds(some.shown), ['2', '1']), L.unreadIds(some.shown));
expect('the count after a read: less what was marked, never below zero, zero for all', same([L.countAfter(5, 2), L.countAfter(1, 3), L.countAfter(7, null), L.countAfter(0, 0)], [3, 0, 0, 0]), null);

// ---------- Time ----------
const now = Date.parse(at(30));
expect('how long ago: now, minutes, hours, days', same([L.ago(at(30), now), L.ago(at(25), now), L.ago('2026-11-22T07:10:00Z', now), L.ago('2026-11-19T10:30:00Z', now)], [{ value: 0, unit: 'second' }, { value: -5, unit: 'minute' }, { value: -3, unit: 'hour' }, { value: -3, unit: 'day' }]), L.ago('2026-11-22T07:10:00Z', now));
expect('a clock behind the server never says "in 2 minutes"', L.ago(at(40), now).value === 0, L.ago(at(40), now));

// ---------- Settings ----------
const cell = (channel, enabled) => ({ channel, enabled, site_default: true, chosen: false, reachable: true, delivered: enabled });
const settings = [
    { kind: 'social.comment', group: 'personal', channels: [cell('in_app', true), cell('email', true)] },
    { kind: 'groups.invited', group: 'context', channels: [cell('in_app', true), cell('push', false)] },
    { kind: 'polls.closed', group: 'surveys', channels: [cell('in_app', true)] },
];
expect('the columns are the channels any kind offers, in order', same(L.offered(settings), ['in_app', 'email', 'push']), L.offered(settings));
expect('the groups in UNA\'s order, one una-rs adds later after them', same(L.groupsOf(settings), ['personal', 'context', 'surveys']), L.groupsOf(settings));
const off = L.withCell(settings, 'social.comment', 'email', cell('email', false));
expect('one switch changes and no other', L.cellOf(off, 'social.comment', 'email').enabled === false && off[1] === settings[1] && off[0].channels[0] === settings[0].channels[0], off);
const merged = L.mergeSaved(off, settings, (key) => key === L.cellKey('social.comment', 'email'));
expect('an answer leaves a switch still being saved as it is shown', L.cellOf(merged, 'social.comment', 'email').enabled === false && L.cellOf(merged, 'groups.invited', 'push').enabled === false, merged);

console.log(failed ? `\n${failed} failed` : '\nall passed');
process.exit(failed ? 1 : 0);
