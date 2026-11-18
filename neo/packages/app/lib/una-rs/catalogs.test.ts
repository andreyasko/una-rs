import test from 'node:test';
import assert from 'node:assert/strict';
import { TTL_MS, createCatalogs, pluralLanguage, translate, type Catalog, type CatalogAnswer } from './catalogs.ts';

const ITEMS = '{count, plural, one {# item} other {# items}}';
const FILES = '{count, plural, one {# файл} few {# файла} many {# файлов} other {# файла}}';
/** Russian as una-rs answers it: its own `files`, English's `items`. */
const RUSSIAN = { locale: 'ru', messages: { files: FILES, items: ITEMS, greet: 'Привет, {name}!' }, plurals: { items: 'en' } };

/** Catalogs over a server that answers from `answers` and a device's store, both of them watched. */
function site(answers: Record<string, CatalogAnswer>) {
    const asked: string[] = [];
    const kept = new Map<string, unknown>();
    let time = 1_000_000;
    const catalogs = createCatalogs({
        request: async (locale) => {
            asked.push(locale);
            return answers[locale] ?? { status: 404, body: null };
        },
        getMeta: async (key) => kept.get(key),
        setMeta: (key, value) => void kept.set(key, value),
        now: () => time,
    });
    return { ...catalogs, asked, kept, answers, later: (ms: number) => void (time += ms) };
}

test('a plural is chosen by the language its message is written in', () => {
    const russian: Catalog = RUSSIAN;
    assert.equal(pluralLanguage(russian, 'files'), 'ru');
    assert.equal(pluralLanguage(russian, 'items'), 'en');
    assert.equal(pluralLanguage(russian, 'no.such.key'), 'ru');
    // Only what the catalog itself names, not what every object has.
    assert.equal(pluralLanguage(russian, 'constructor'), 'ru');
    assert.equal(translate(russian, 'files', { count: 21 }), '21 файл');
    assert.equal(translate(russian, 'files', { count: 3 }), '3 файла');
    // English's message by English's rules: by Russian's, 21 would be "item".
    assert.equal(translate(russian, 'items', { count: 21 }), '21 items');
    assert.equal(translate(russian, 'items', { count: 1 }), '1 item');
    assert.equal(translate(russian, 'greet', { name: 'Ana' }), 'Привет, Ana!');
    assert.equal(translate(russian, 'greet'), 'Привет, {name}!');
    assert.equal(translate(russian, 'no.such.key', { count: 1 }), '');
    assert.equal(translate(russian, 'toString'), '');
});

test('a catalog that doesn’t say whose its plurals are is read without a language', () => {
    const unknown: Catalog = { ...RUSSIAN, plurals: null };
    assert.equal(pluralLanguage(unknown, 'files'), undefined);
    // Not by Russian's rules, which would be wrong for `items`: `=N` or `other`.
    assert.equal(translate(unknown, 'items', { count: 1 }), '1 items');
    assert.equal(translate(unknown, 'files', { count: 21 }), '21 файла');
    assert.equal(translate({ ...unknown, messages: { n: '{n, plural, =0 {none} other {#}}' } }, 'n', { n: 0 }), 'none');
});

test('a stored plural that isn’t one is shown as written', () => {
    const broken: Catalog = { locale: 'ru', messages: { open: '{count, plural, one {# вещь} few {# вещи}', early: '{count, plural, other {a {{b}} c}}' }, plurals: {} };
    assert.equal(translate(broken, 'open', { count: 3 }), '{count, plural, one {# вещь} few {# вещи}');
    assert.equal(translate(broken, 'early', { count: 1 }), 'a {b c}}');
});

test('a catalog is asked for once and kept a few minutes, whole', async () => {
    const s = site({ ru: { status: 200, body: RUSSIAN } });
    const first = await s.catalogWithPlurals('RU');
    assert.deepEqual(first, RUSSIAN);
    assert.equal(await s.catalogWithPlurals('ru'), first);
    // The messages are the same catalog's, the same object.
    assert.equal(await s.catalog('ru'), first.messages);
    assert.deepEqual(s.asked, ['ru']);
    // Kept on the device in one piece.
    assert.deepEqual(s.kept.get('catalog-full:ru'), RUSSIAN);
    s.later(TTL_MS - 1);
    await s.catalog('ru');
    assert.deepEqual(s.asked, ['ru']);
    s.later(1);
    await s.catalog('ru');
    assert.deepEqual(s.asked, ['ru', 'ru']);
});

test('the language una-rs answered in is the catalog’s, not the one asked for', async () => {
    const s = site({ 'ru-ru': { status: 200, body: { ...RUSSIAN, locale: 'ru' } }, 'pt-br': { status: 200, body: { locale: 'PT', messages: { items: ITEMS }, plurals: {} } } });
    const russian = await s.catalogWithPlurals('ru-RU');
    assert.equal(russian.locale, 'ru');
    assert.equal(translate(russian, 'files', { count: 21 }), '21 файл');
    assert.equal((await s.catalogWithPlurals('pt-BR')).locale, 'pt');
});

test('a page’s messages start the cache, but aren’t a whole catalog', async () => {
    const s = site({ 'ru-ru': { status: 200, body: RUSSIAN } });
    const seeded = { items: ITEMS, files: FILES };
    s.seedCatalog('ru-RU', seeded);
    // Reading messages needs no request.
    assert.equal(await s.catalog('ru-ru'), seeded);
    assert.deepEqual(s.asked, []);
    // Filling one in does: the seed doesn't say which language answered or whose the plurals are.
    const full = await s.catalogWithPlurals('ru-RU');
    assert.deepEqual(s.asked, ['ru-ru']);
    assert.equal(full.locale, 'ru');
    assert.deepEqual(full.plurals, { items: 'en' });
    assert.equal(translate(full, 'items', { count: 21 }), '21 items');
    // From then on the messages are that answer's too, and nothing is asked again.
    assert.equal(await s.catalog('ru-RU'), full.messages);
    assert.equal(await s.catalogWithPlurals('ru-ru'), full);
    assert.deepEqual(s.asked, ['ru-ru']);
    // A seed never replaces what is there.
    s.seedCatalog('ru-ru', { items: 'other' });
    assert.equal(await s.catalog('ru-ru'), full.messages);
});

test('a language una-rs doesn’t have is English’s catalog, by English’s rules', async () => {
    const english = { locale: 'en', messages: { items: ITEMS }, plurals: {} };
    const s = site({ en: { status: 200, body: english } });
    const got = await s.catalogWithPlurals('xx');
    assert.deepEqual(got, english);
    assert.deepEqual(s.asked, ['xx', 'en']);
    assert.equal(translate(got, 'items', { count: 1 }), '1 item');
    // English itself missing: nothing, and asked again next time.
    const none = site({});
    assert.deepEqual(await none.catalogWithPlurals('en'), { locale: 'en', messages: {}, plurals: {} });
    assert.deepEqual(await none.catalog('en'), {});
    assert.deepEqual(none.asked, ['en', 'en']);
});

test('a server from before plurals leaves them unknown', async () => {
    const s = site({ ru: { status: 200, body: { locale: 'ru', messages: { items: ITEMS } } } });
    const got = await s.catalogWithPlurals('ru');
    assert.equal(got.plurals, null);
    assert.equal(translate(got, 'items', { count: 1 }), '1 items');
});

test('offline, the catalog is the one last seen, whole', async () => {
    const s = site({ ru: { status: 200, body: RUSSIAN } });
    await s.catalogWithPlurals('ru');
    s.later(TTL_MS);
    s.answers.ru = { status: 503, body: null };
    const offline = await s.catalogWithPlurals('ru');
    assert.deepEqual(offline, RUSSIAN);
    assert.equal(translate(offline, 'items', { count: 21 }), '21 items');
    // Not kept as an answer: asked again next time.
    await s.catalog('ru');
    assert.deepEqual(s.asked, ['ru', 'ru', 'ru']);
});

test('offline with only the messages an older app kept, plurals have no language', async () => {
    const s = site({ ru: { status: 503, body: null } });
    s.kept.set('catalog:ru', RUSSIAN.messages);
    const offline = await s.catalogWithPlurals('ru');
    assert.deepEqual(offline, { locale: 'ru', messages: RUSSIAN.messages, plurals: null });
    // Not Russian's rules for English's words.
    assert.equal(translate(offline, 'items', { count: 1 }), '1 items');
    assert.equal(await s.catalog('ru'), RUSSIAN.messages);
    // Nothing kept at all: an empty catalog.
    const empty = site({ ru: { status: 503, body: null } });
    assert.deepEqual(await empty.catalogWithPlurals('ru'), { locale: 'ru', messages: {}, plurals: null });
    // Something else under the key isn't taken for a catalog.
    const odd = site({ ru: { status: 503, body: null } });
    odd.kept.set('catalog-full:ru', { messages: RUSSIAN.messages });
    assert.equal((await odd.catalogWithPlurals('ru')).plurals, null);
});
