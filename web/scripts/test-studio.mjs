// Studio's small rules, run as they are (type stripping):
//
// - src/studio/numbers.ts reads a decimal comma and refuses what isn't a
//   number, so `1,5` or `abc` never goes out as NaN (JSON `null`, which
//   una-rs reads as no limit), and refuses `1,000` as ambiguous rather than
//   read it as 1.
// - src/app/studio-access.ts opens Studio to whoever an area's routes let
//   in: a Studio permission, or a member permission such as
//   `admin.assign_roles` that Accounts' routes accept; not to a member
//   holding neither.
// - src/studio/plurals.ts writes a language's plural forms into a message
//   on the argument its plural counts, keeping the text around it, and
//   says which forms a message lacks.
// - src/studio/block-keys.ts gives una-rs's answer to a saved page the keys
//   its blocks were sent under, by cell: una-rs answers the blocks by cell,
//   not in the order sent, so a key matched by its place in the whole list
//   went to another block.
// - Moderation (src/studio/reports.ts, areas.ts) opens for `social.moderate`,
//   a member permission no Studio role holds, and not for Studio roles
//   alone; its buttons are the document's `ReportResolution`, only Delete
//   asks first, and every action, type, kind and reason is worded in English
//   and Russian.
// - src/studio/bulk.ts sends a write for each row picked a few at a time and
//   lets them all finish, so one failure neither hides the others' outcome nor
//   leaves writes on their way; Cancel in the confirm dialog sends no more.
// - src/studio/paged.ts keeps only the last answer asked for: a slow one for
//   a filter left since doesn't replace the rows of the one chosen; and it
//   reads on from the cursor a page gave.
// - src/studio/content-categories.ts draws the tree and who sees each category
//   once the ones above it count, moves one with as few writes as will do and
//   never past another by accident, keeps the tree within una-rs's depth, and
//   sends what an edit left alone as it is now, not as it was when it opened.
//
//   node scripts/test-studio.mjs

import { registerHooks } from 'node:module';

// The sources import each other without an extension, as Vite resolves them.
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

const { parseNumber, parseOptional } = await import('../src/studio/numbers.ts');
const { canOpenStudio } = await import('../src/app/studio-access.ts');
const { findPlural, missingForms, pluralTemplate } = await import('../src/studio/plurals.ts');
const { keysAsSent } = await import('../src/studio/block-keys.ts');
const { sendEach } = await import('../src/studio/bulk.ts');
const { paged } = await import('../src/studio/paged.ts');

let failed = 0;
function expect(name, ok, observed) {
    if (!ok) failed += 1;
    console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}${ok ? '' : `: ${JSON.stringify(observed)}`}`);
}

// ---------- A write for each row picked ----------
{
    const ids = Array.from({ length: 10 }, (_, i) => `${i}`);
    const run = async (answer) => {
        const seen = { sent: [], finished: 0, most: 0 };
        let out = 0;
        const failure = await sendEach(ids, async (id) => {
            seen.sent.push(id);
            seen.most = Math.max(seen.most, ++out);
            await new Promise((r) => setTimeout(r, id === '1' ? 1 : 5));
            out--;
            seen.finished++;
            answer(id);
        });
        return { ...seen, left: out, failure };
    };
    const fine = await run(() => {});
    expect('every row picked is written once, a few at a time', fine.sent.join() === ids.join() && fine.most > 1 && fine.most <= 4 && fine.failure === null, fine);
    const some = await run((id) => {
        if (id === '1' || id === '6') throw new Error(id);
    });
    expect('one that fails leaves none of the others unsent or on its way, and the first failure is told', some.finished === ids.length && some.left === 0 && some.failure?.error.message === '1', some);
    const closed = await run(() => {
        throw Object.assign(new Error('confirmation_required'), { dismissed: true });
    });
    expect('a confirmation closed sends no more', closed.sent.length <= 4 && closed.left === 0 && closed.failure?.error.dismissed === true, closed);
    expect('nothing picked sends nothing', (await sendEach([], () => Promise.reject(new Error('sent')))) === null);
}

// ---------- A list read a page at a time ----------
{
    const real = globalThis.fetch;
    const asked = [];
    globalThis.fetch = (url) => new Promise((resolve, reject) => {
        const at = new URL(url, 'http://una.test');
        asked.push({
            query: at.searchParams.toString(),
            answer: (items, next_cursor = null) => resolve(Response.json({ items, next_cursor })),
            fail: () => reject(new TypeError('offline')),
        });
    });
    let status = 'pending';
    const list = paged('/admin/agents/approvals', () => ({ limit: '20', status }));
    const seen = () => ({ items: list.items(), next: list.next(), busy: list.busy(), error: !!list.error() });
    const pending = list.reload();
    status = 'rejected';
    const rejected = list.reload();
    asked[1].answer(['r1', 'r2'], 'c1');
    await rejected;
    asked[0].answer(['p1']);
    await pending;
    expect('a slow answer for the filter left does not replace the one chosen', seen().items.join() === 'r1,r2' && seen().next === 'c1' && !seen().busy, seen());
    const more = list.more();
    expect('the next page is asked from the cursor, with the same filter', asked[2].query === 'limit=20&status=rejected&cursor=c1' && list.busy(), asked[2].query);
    asked[2].answer(['r3']);
    await more;
    expect('and added to the rows, with no more after the last', seen().items.join() === 'r1,r2,r3' && seen().next === null, seen());
    const late = list.reload();
    status = 'approved';
    const last = list.reload();
    asked[4].answer(['a1'], 'c2');
    await last;
    asked[3].fail();
    await late;
    expect('a request left that fails says nothing', seen().items.join() === 'a1' && !seen().error, seen());
    status = 'cancelled';
    const lost = list.reload();
    asked[5].fail();
    await lost;
    expect('a list that did not come offers no more of the one before', seen().error && seen().next === null, seen());
    globalThis.fetch = real;
}

expect('1,5 is one and a half', parseNumber('1,5').value === 1.5, parseNumber('1,5'));
expect('1.5 is one and a half', parseNumber('1.5').value === 1.5, parseNumber('1.5'));
expect('10 000 is ten thousand', parseNumber('10 000').value === 10000, parseNumber('10 000'));
for (const raw of ['abc', '1,5,0', '1e3', '0x10', 'Infinity', '', '1,000.5']) {
    const r = parseNumber(raw);
    expect(`${JSON.stringify(raw)} is no number`, r.error !== undefined && r.value === undefined, r);
}
// A comma or a point before three digits is thousands in one language and a
// fraction in another: refused, never read as 1 or 10 for 1000 or 10000.
for (const raw of ['1,000', '10,000', '100,000', '1,000,000', '-1,000', '1,000.5', '1.000', '10.000', '1.000.000', '-1.000', '1.000,5', '1.500']) {
    const r = parseNumber(raw);
    expect(`${JSON.stringify(raw)} is ambiguous`, r.error === 'web.studio.settings.ambiguous_number' && r.value === undefined, r);
}
// A whole number has no fraction to write: any point or comma is refused.
for (const raw of ['1,000', '1.000', '10.000', '1,0000', '01,000', '1.0', '1,5', '10,000']) {
    const r = parseNumber(raw, { integer: true });
    expect(`a whole number refuses ${JSON.stringify(raw)}`, r.error === 'web.studio.settings.whole_number' && r.value === undefined, r);
}
expect('an optional whole number refuses 10.000', parseOptional('10.000', { integer: true }).error === 'web.studio.settings.whole_number', parseOptional('10.000', { integer: true }));
expect('an optional whole number refuses 10,000', parseOptional('10,000', { integer: true }).error === 'web.studio.settings.whole_number', parseOptional('10,000', { integer: true }));
expect('10 000 is a whole ten thousand', parseNumber('10 000', { integer: true }).value === 10000, parseNumber('10 000', { integer: true }));
expect('0.500 is a half', parseNumber('0.500').value === 0.5, parseNumber('0.500'));
expect('1.25 is one and a quarter', parseNumber('1.25').value === 1.25, parseNumber('1.25'));
expect('0,500 is a half', parseNumber('0,500').value === 0.5, parseNumber('0,500'));
expect('1,25 is one and a quarter', parseNumber('1,25').value === 1.25, parseNumber('1,25'));
expect('1,2345 is a fraction', parseNumber('1,2345').value === 1.2345, parseNumber('1,2345'));
expect('1 000,5 is a decimal comma after a space between thousands', parseNumber('1 000,5').value === 1000.5, parseNumber('1 000,5'));
expect('1000 is a thousand', parseNumber('1000', { integer: true }).value === 1000, parseNumber('1000', { integer: true }));
expect('a whole number refuses 1,5', parseNumber('1,5', { integer: true }).error === 'web.studio.settings.whole_number', parseNumber('1,5', { integer: true }));
expect('a count of at least 1 refuses 0', parseNumber('0', { integer: true, min: 1 }).error === 'problem.out_of_range', parseNumber('0', { integer: true, min: 1 }));
expect('a limit refuses -2', parseNumber('-2', { min: 0 }).error === 'problem.out_of_range', parseNumber('-2', { min: 0 }));
expect('an empty optional field is null', parseOptional('  ').value === null, parseOptional('  '));
expect('an optional field still refuses abc', parseOptional('abc').error !== undefined, parseOptional('abc'));

const me = (permissions) => ({ permissions, studio_roles: [] });
expect('a Studio permission opens Studio', canOpenStudio(me(['posts.create', 'studio.content'])), null);
expect('admin.assign_roles alone opens Studio (Accounts)', canOpenStudio(me(['posts.create', 'admin.assign_roles'])), null);
expect('social.moderate alone opens Studio (home)', canOpenStudio(me(['social.moderate'])), null);
expect('a plain member gets no Studio', !canOpenStudio(me(['posts.create', 'comments.create'])), null);
expect('a guest gets no Studio', !canOpenStudio(null), null);

const RU = ['one', 'few', 'many', 'other'];
// The plural is on the argument it counts, whatever the other arguments are called, and the rest stays.
const others = '{actor} and {others, plural, one {# other} other {# others}}';
expect('the plural counts others, not the actor', findPlural(others)?.arg === 'others', findPlural(others));
expect(
    "Russian forms go into the plural, keeping '{actor} and' and the branches it has",
    pluralTemplate(others, RU) === '{actor} and {others, plural, one {# other} few {…} many {…} other {# others}}',
    pluralTemplate(others, RU),
);
const named = 'Hello {name}: {count, plural, =0 {nothing} one {# new} other {# new}} today';
expect(
    'an argument named with an n is not taken for the count, and =0 is kept',
    pluralTemplate(named, RU) === 'Hello {name}: {count, plural, =0 {nothing} one {# new} few {…} many {…} other {# new}} today',
    pluralTemplate(named, RU),
);
expect("a form the language lacks goes: English has no few", pluralTemplate('{n, plural, one {a} few {b} other {c}}', ['one', 'other']) === '{n, plural, one {a} other {c}}', pluralTemplate('{n, plural, one {a} few {b} other {c}}', ['one', 'other']));
expect('a message with no plural gets no template', pluralTemplate('Hello {name}', RU) === null, pluralTemplate('Hello {name}', RU));
expect('{{ is a literal brace, not a plural', findPlural('{{n, plural, one {a} other {b}}') === null, findPlural('{{n, plural, one {a} other {b}}'));
expect('a branch may hold an argument', findPlural('{n, plural, one {{who} has one} other {{who} has #}}')?.branches.map((b) => b.text).join('|') === '{who} has one|{who} has #', findPlural('{n, plural, one {{who} has one} other {{who} has #}}'));
expect('missing forms: Russian lacks few and many in an English plural', missingForms(others, RU).join() === 'few,many', missingForms(others, RU));
expect('missing forms: none for a message without a plural', missingForms('one {x} plural, few', RU).length === 0, missingForms('one {x} plural, few', RU));
expect('missing forms: words in the text are not forms', missingForms('few {n} of {n, plural, one {#} other {#}}', RU).join() === 'few,many', missingForms('few {n} of {n, plural, one {#} other {#}}', RU));

// una-rs's answer to a saved page: new ids, the blocks by cell and then in the order sent within it
// (una-layout's write_blocks and load_page, `ORDER BY cell, position`).
const answered = (sent) => sent.map((b, i) => ({ b, i })).sort((x, y) => (x.b.cell < y.b.cell ? -1 : x.b.cell > y.b.cell ? 1 : x.i - y.i)).map(({ b }, n) => ({ cell: b.cell, title: b.title, key: `id-${n}` }));
const keyed = (sent) => keysAsSent(sent, answered(sent)).map((b) => `${b.key}=${b.cell}:${b.title}`).join();
// The builder's list after Add put a block in `main` behind the one in `side`: the answer has `main`'s two first.
const added = [
    { key: '11', cell: 'main', title: 'M1' },
    { key: '12', cell: 'side', title: 'S1' },
    { key: 'new-1', cell: 'main', title: 'NEW' },
];
expect('a block added to main keeps its key when una-rs answers side after main', keyed(added) === '11=main:M1,new-1=main:NEW,12=side:S1', keyed(added));
// Moved to the end of another cell: `place` puts it last in the list, whatever the cell.
const moved = [
    { key: 'b', cell: 'side', title: 'B' },
    { key: 'c', cell: 'main', title: 'C' },
    { key: 'a', cell: 'main', title: 'A' },
];
expect("a cell's blocks keep their keys in the cell's order", keyed(moved) === 'c=main:C,a=main:A,b=side:B', keyed(moved));
const three = [
    { key: 'r', cell: 'right', title: 'R' },
    { key: 'l', cell: 'left', title: 'L' },
    { key: 'm2', cell: 'main', title: 'M2' },
    { key: 'l2', cell: 'left', title: 'L2' },
];
expect('three cells sent out of order', keyed(three) === 'l=left:L,l2=left:L2,m2=main:M2,r=right:R', keyed(three));
expect('a list already in una-rs\'s order keeps every key', keyed([added[0], added[2], added[1]]) === '11=main:M1,new-1=main:NEW,12=side:S1', keyed([added[0], added[2], added[1]]));
// Never a key twice, and a block una-rs answered that wasn't sent keeps the answer's own.
const extra = keysAsSent([{ key: 'k', cell: 'main' }], [{ key: 'id-0', cell: 'main' }, { key: 'id-1', cell: 'main' }, { key: 'id-2', cell: 'side' }]).map((b) => b.key);
expect('a block that was not sent keeps the key of the answer', extra.join() === 'k,id-1,id-2', extra);
const input = [{ key: 'k', cell: 'main' }];
keysAsSent(input, [{ key: 'id-0', cell: 'main' }]);
expect('what was sent is left as it was', input.length === 1 && input[0].key === 'k', input);

// ---------- Moderation (src/studio/reports.ts, areas.ts) ----------
{
    const { readFileSync } = await import('node:fs');
    const { AREAS, CATEGORIES } = await import('../src/studio/areas.ts');
    const { holds } = await import('../src/app/studio-access.ts');
    const { TYPES, asksFirst, destructive, onePerSubject } = await import('../src/studio/reports.ts');
    const doc = JSON.parse(readFileSync(new URL('../../openapi.json', import.meta.url), 'utf8'));
    const catalogs = ['en', 'ru'].map((l) => [l, JSON.parse(readFileSync(new URL(`../../crates/una-web/i18n/${l}.json`, import.meta.url), 'utf8'))]);
    const apps = AREAS.filter((a) => a.slug !== 'home');
    expect('every built-in Studio app declares one of the 7 canonical categories', apps.every((a) => a.category && CATEGORIES.includes(a.category)), apps.map((a) => [a.slug, a.category]));
    for (const [locale, words] of catalogs) {
        const labels = CATEGORIES.map((c) => words[`web.studio.category.${c}`]);
        expect(`every Studio category is worded as a single word in ${locale}`, labels.every((l) => typeof l === 'string' && l.length > 0 && !/\s/.test(l)), labels);
    }
    const moderation = AREAS.find((a) => a.slug === 'moderation');
    const member = (permissions) => ({ permissions, studio_roles: [] });
    expect('Moderation opens for social.moderate, a member permission', !!moderation && holds(member(['social.moderate']), moderation.holds ?? []), moderation);
    expect('Moderation stays shut to a Studio role without it', !!moderation && !holds(member(['studio.content', 'studio.users']), moderation.holds ?? []) && moderation.opens.length === 0, moderation);
    const actions = doc.components.schemas.ReportResolution.enum;
    expect('the actions are the document’s', actions.join() === 'dismiss,reject,delete', actions);
    const report = (id, subject_type, target_id) => ({ id, subject_type, target_id });
    const open = [report('1', 'content', '7'), report('2', 'content', '7'), report('3', 'profile', '7'), report('4', 'content', '8'), report('5', 'content', '7')];
    const dismissed = onePerSubject(open, new Set(['2', '3', '5']));
    expect('of the reports picked, one for each subject is dismissed: una-rs closes the others with it', dismissed.join() === '2,3', dismissed);
    expect('only delete asks first, and only dismiss is plain', actions.filter(asksFirst).join() === 'delete' && actions.filter((a) => !destructive(a)).join() === 'dismiss', actions);
    for (const [locale, words] of catalogs) {
        const missing = [
            ...actions.flatMap((a) => [`web.studio.moderation.action.${a}`, `web.studio.moderation.done.${a}`]),
            ...TYPES.map((k) => `web.studio.moderation.type.${k}`),
            ...['comment', 'person', 'organization', 'group', 'message'].map((k) => `web.studio.moderation.kind.${k}`),
            ...doc.components.schemas.ReportReason.enum.map((r) => `web.report.reason.${r}`),
        ].filter((k) => !(k in words));
        expect(`every action, type and reason is worded in ${locale}`, missing.length === 0, missing);
    }
    // The queue's types are what the document says a report may name.
    const said = doc.components.schemas.NewReport.properties.subject_type.description ?? '';
    expect('each type the screen offers is one the document names', TYPES.every((k) => said.includes(`\`${k}\``)), said);
}

// ---------- Categories (src/studio/content-categories.ts, areas.ts) ----------
{
    const { readFileSync } = await import('node:fs');
    const { AREAS } = await import('../src/studio/areas.ts');
    const { ROUTE_PERMISSIONS } = await import('../src/studio/permissions.gen.ts');
    const { CATEGORY_ICONS, lastPosition, merged, moved: moves, parents, rows, slugFrom, slugOk } = await import('../src/studio/content-categories.ts');

    const area = AREAS.find((a) => a.slug === 'categories');
    const needs = area.opens.map((r) => ROUTE_PERMISSIONS[r].join());
    expect("Categories opens for studio.content or either kind's own permission", needs.join('|') === 'studio.content,discussions.manage_categories|studio.content,posts.manage_categories', needs);
    for (const p of ['discussions.manage_categories', 'posts.manage_categories']) expect(`${p} alone opens Studio (Categories)`, canOpenStudio(me([p])), null);

    const glyphs = readFileSync(new URL('../src/cards/glyphs.tsx', import.meta.url), 'utf8').match(/const CATEGORY_GLYPHS[^[]*\[([^\]]*)\]/)[1].match(/'[^']+'/g).map((x) => x.slice(1, -1));
    // `msg` is that file's own name for an icon, not one of Lucide's.
    expect("the icons offered are those the members' pages draw", [...CATEGORY_ICONS].sort().join() === glyphs.filter((g) => g !== 'msg').sort().join(), { offered: CATEGORY_ICONS, drawn: glyphs });
    for (const l of ['en', 'ru']) {
        const words = JSON.parse(readFileSync(new URL(`../../crates/una-web/i18n/${l}.json`, import.meta.url), 'utf8'));
        const missing = CATEGORY_ICONS.filter((i) => !(`web.studio.content_categories.icon.${i}` in words));
        expect(`each icon is named in ${l}`, missing.length === 0, missing);
    }

    const cat = (id, parent_id, position, visible_to = null) => ({ id, parent_id, position, visible_to, slug: id, name: id });
    const all = [cat('a', null, 0), cat('b', null, 0, ['mod', 'premium']), cat('b1', 'b', 0, ['premium', 'admin']), cat('c', null, 0), cat('b2', 'b', 5), cat('b11', 'b1', 0, [])];
    const shown = rows(all);
    expect('each category is followed by those inside it', shown.map((r) => `${r.depth}${r.category.id}`).join() === '0a,0b,1b1,2b11,1b2,0c', shown);
    const seen = Object.fromEntries(shown.map((r) => [r.category.id, r.seen && r.seen.join('+')]));
    expect('a limit counts inside: both must let a role in, and an empty one lets nobody', seen.a === null && seen.b === 'mod+premium' && seen.b1 === 'premium' && seen.b2 === 'mod+premium' && seen.b11 === '', seen);
    expect('a category whose parent is gone is shown at the top', rows([cat('x', 'gone', 0)]).length === 1, rows([cat('x', 'gone', 0)]));

    const apply = (list, writes) => {
        const at = new Map(writes.map((w) => [w.id, w.position]));
        return list.map((c) => ({ ...c, position: at.get(c.id) ?? c.position })).sort((x, y) => x.position - y.position || x.name.localeCompare(y.name));
    };
    const tops = (list) => list.filter((c) => c.parent_id === null).map((c) => c.id).join('');
    const flat = ['a', 'b', 'c', 'd'].map((id) => cat(id, null, 0));
    const every = [];
    for (const list of [flat, flat.map((c, i) => ({ ...c, position: i })), flat.map((c, i) => ({ ...c, position: i * 10 })), flat.map((c, i) => ({ ...c, position: i < 2 ? 0 : 1 }))]) {
        for (let from = 0; from < 4; from += 1) {
            for (let to = 0; to < 4; to += 1) {
                const want = ['a', 'b', 'c', 'd'];
                want.splice(to, 0, ...want.splice(from, 1));
                const got = tops(apply(list, moves(list, list[from].id, to)));
                if (got !== want.join('')) every.push({ positions: list.map((c) => c.position), from, to, got });
            }
        }
    }
    expect('a move lands where it was put, whatever the positions were', every.length === 0, every);
    expect('where there is room, a move writes one position', moves(flat.map((c, i) => ({ ...c, position: i * 10 })), 'd', 1).length === 1, moves(flat.map((c, i) => ({ ...c, position: i * 10 })), 'd', 1));
    expect('a move writes no category under another parent', moves(all, 'b2', 0).every((w) => w.id.startsWith('b')), moves(all, 'b2', 0));
    expect('no move, no write', moves(flat, 'a', 0).length + moves(flat, 'a', -1).length + moves(flat, 'a', 4).length + moves(flat, 'gone', 1).length === 0, null);
    // Cut short after any of its writes, the others are still in their order.
    const cut = moves(flat, 'd', 1);
    const kept = cut.map((_, n) => tops(apply(flat, cut.slice(0, n + 1))).replace('d', ''));
    expect('a move cut short leaves the others in their order', kept.every((o) => o === 'abc'), kept);

    const deep = [cat('1', null, 0), cat('2', '1', 0), cat('3', '2', 0), cat('4', '3', 0), cat('x', null, 1), cat('y', 'x', 0)];
    const into = (id) => parents(deep, id).map((r) => r.category.id).join('');
    expect('a new category goes inside any but the fourth level', into(null) === '123xy', into(null));
    expect('one that holds another needs room for both, and never goes inside itself', into('x') === '12' && into('1') === '', [into('x'), into('1')]);
    expect('a new one comes after its siblings', lastPosition(all, 'b') === 6 && lastPosition(all, 'a') === 0, [lastPosition(all, 'b'), lastPosition(all, 'a')]);

    expect('a short name from a name', slugFrom('  Café & Crème — №2! ') === 'cafe-creme-no2', slugFrom('  Café & Crème — №2! '));
    expect('none from a name with no Latin letters', slugFrom('Новости') === '' && !slugOk(''), slugFrom('Новости'));
    expect('a long one is cut without a dash at its end', slugOk(slugFrom('word '.repeat(30))) && !slugFrom('word '.repeat(30)).endsWith('-'), slugFrom('word '.repeat(30)));

    const opened = cat('a', null, 0);
    const now = { ...opened, visible_to: ['mod'], position: 3 };
    const sent = merged(opened, now, { name: 'New', slug: 'a', visible_to: null });
    expect('an edit that leaves the limit alone keeps the one put on it meanwhile', sent.name === 'New' && sent.visible_to?.join() === 'mod' && sent.position === 3, sent);
    expect('an edit that lifts a limit lifts it', merged(now, now, { visible_to: null }).visible_to === null, merged(now, now, { visible_to: null }));
}

if (failed > 0) process.exit(1);
