import test from 'node:test';
import assert from 'node:assert/strict';
import {
    appendPage,
    clearedRow,
    countDelta,
    currentText,
    keepDrafts,
    moved,
    neighbour,
    percent,
    replay,
    savedRow,
    settleDraft,
    unlisted,
    withDraft,
    type MessageKey,
    type Unsaved,
} from './key-rows.ts';

function row(key: string, over: Partial<MessageKey> = {}): MessageKey {
    return {
        locale: 'fr',
        key,
        module: 'posts',
        arguments: [],
        english: 'English',
        builtin: null,
        message: null,
        source: null,
        updated_at: null,
        editable: true,
        orphaned: false,
        stale: false,
        ...over,
    };
}

const stored = { message: 'Bonjour', source: 'admin' as const, updated_at: '2026-11-18T10:00:00Z' };

test('a row shows the site’s wording, else the built-in one, else nothing', () => {
    assert.equal(currentText(row('a', { message: 'Mine', builtin: 'Theirs' })), 'Mine');
    assert.equal(currentText(row('a', { builtin: 'Theirs' })), 'Theirs');
    assert.equal(currentText(row('a')), '');
});

test('a save stores the text, or returns the row to its built-in one', () => {
    const before = row('a', { builtin: 'Salut', message: 'Coucou', stale: true });
    assert.deepEqual(savedRow(before, stored), { ...before, ...stored, stale: false });
    assert.deepEqual(savedRow(before, null), { ...before, message: null, source: null, updated_at: null, stale: false });
    assert.deepEqual(clearedRow(before), savedRow(before, null));
});

test('the count moves only when a built-in key gains or loses its words', () => {
    const missing = row('a');
    assert.equal(countDelta(missing, savedRow(missing, stored)), 1, 'first words for a key');
    const written = savedRow(missing, stored);
    assert.equal(countDelta(written, savedRow(written, { ...stored, message: 'Salut' })), 0, 'other words for a key that had some');
    assert.equal(countDelta(written, clearedRow(written)), -1, 'cleared with nothing built in');
    const shipped = row('b', { builtin: 'Salut', message: 'Coucou' });
    assert.equal(countDelta(shipped, clearedRow(shipped)), 0, 'reset to the built-in text');
    assert.equal(countDelta(row('b', { builtin: 'Salut' }), savedRow(row('b', { builtin: 'Salut' }), stored)), 0, 'changed from the built-in text');
});

test('the site’s own keys, labels and orphans aren’t counted', () => {
    const own = row('custom.motto', { module: 'custom', english: null });
    assert.equal(countDelta(own, savedRow(own, stored)), 0);
    const label = row('form.person.diet', { module: 'fields', editable: false });
    assert.equal(countDelta(label, savedRow(label, stored)), 0);
    const orphan = row('old.key', { module: null, editable: false, orphaned: true, message: 'x' });
    assert.equal(countDelta(orphan, null), 0);
});

test('progress is 100 only when nothing is left', () => {
    assert.equal(percent(0, 728), 0);
    assert.equal(percent(1, 728), 0);
    assert.equal(percent(364, 728), 50);
    assert.equal(percent(727, 728), 99);
    assert.equal(percent(728, 728), 100);
    assert.equal(percent(800, 728), 100);
    assert.equal(percent(0, 0), 100);
    assert.equal(percent(-3, 10), 0);
});

test('an answer asked for before a save gets the saved rows put back', () => {
    const rows = [row('a'), row('b'), row('c')];
    assert.equal(replay(rows, []), rows);
    const saved = savedRow(row('b'), stored);
    assert.deepEqual(replay(rows, [{ key: 'b', next: saved }]).map((r) => r.message), [null, 'Bonjour', null]);
    // The last change to a key is the one that holds; a row deleted here stays gone.
    const again = savedRow(row('b'), { ...stored, message: 'Salut' });
    assert.deepEqual(replay(rows, [{ key: 'b', next: saved }, { key: 'b', next: again }, { key: 'c', next: null }]).map((r) => [r.key, r.message]), [['a', null], ['b', 'Salut']]);
    // A change to a row the answer doesn't have adds nothing.
    assert.deepEqual(replay(rows, [{ key: 'z', next: row('z') }]).map((r) => r.key), ['a', 'b', 'c']);
});

test('the next page leaves out keys already shown', () => {
    const shown = [row('custom.new', { module: 'custom' }), row('a')];
    assert.deepEqual(appendPage(shown, [row('b'), row('custom.new', { module: 'custom' }), row('c')]).map((r) => r.key), ['custom.new', 'a', 'b', 'c']);
});

test('text that is what the language already has is no draft', () => {
    const a = row('a', { builtin: 'Salut' });
    let drafts: Unsaved = new Map();
    drafts = withDraft(drafts, a, 'Coucou');
    assert.deepEqual([...drafts.keys()], ['a']);
    assert.equal(drafts.get('a')?.text, 'Coucou');
    drafts = withDraft(drafts, a, 'Salut');
    assert.equal(drafts.size, 0);
    // Nothing to drop: the same map, so nothing redraws.
    assert.equal(withDraft(drafts, a, null), drafts);
    assert.equal(withDraft(drafts, a, 'Salut'), drafts);
});

test('a key named as an object’s own parts is a draft like any other', () => {
    let drafts: Unsaved = new Map();
    for (const key of ['__proto__', 'constructor', 'toString']) drafts = withDraft(drafts, row(key), 'x');
    assert.deepEqual([...drafts.keys()], ['__proto__', 'constructor', 'toString']);
});

test('a save clears the draft only if it is still what was sent', () => {
    const a = row('a');
    const typed = withDraft(new Map(), a, 'Bonjour');
    const saved = savedRow(a, stored);
    assert.equal(settleDraft(typed, 'a', saved, 'Bonjour').size, 0);
    // Typed on while the save was on its way: the newer text stays, against the saved row.
    const typedOn = withDraft(new Map(), a, 'Bonjour à tous');
    const kept = settleDraft(typedOn, 'a', saved, 'Bonjour');
    assert.deepEqual(kept.get('a'), { row: saved, text: 'Bonjour à tous' });
    // Typed back to what the row now has: no draft.
    assert.equal(settleDraft(withDraft(new Map(), a, 'Bonjour'), 'a', saved).size, 0);
    // A row that is gone takes its draft along; other keys are left alone.
    assert.equal(settleDraft(typed, 'a', null).size, 0);
    assert.equal(settleDraft(typed, 'b', saved, 'Bonjour'), typed);
});

test('drafts outlive a list read again, and drop when the row came back saying the same', () => {
    const a = row('a');
    const b = row('b');
    let drafts: Unsaved = withDraft(withDraft(new Map(), a, 'Un'), b, 'Deux');
    // The same rows: nothing changes, not even the map.
    assert.equal(keepDrafts(drafts, [a, b]), drafts);
    // `a` was imported meanwhile with other words: the draft stays, against the new row.
    const imported = savedRow(a, { ...stored, message: 'Importé' });
    drafts = keepDrafts(drafts, [imported]);
    assert.deepEqual(drafts.get('a'), { row: imported, text: 'Un' });
    assert.equal(drafts.get('b')?.text, 'Deux', 'a row the answer lacks keeps its draft');
    // `b` came back saying what was typed: no draft left.
    drafts = keepDrafts(drafts, [savedRow(b, { ...stored, message: 'Deux' })]);
    assert.deepEqual([...drafts.keys()], ['a']);
});

test('rows with unsaved text the list no longer shows are set apart', () => {
    const a = row('a');
    const b = row('b');
    const drafts = withDraft(withDraft(new Map(), b, 'Deux'), a, 'Un');
    assert.deepEqual(unlisted(drafts, [a, b]), []);
    assert.deepEqual(unlisted(drafts, [a]).map((d) => d.row.key), ['b']);
    assert.deepEqual(unlisted(drafts, []).map((d) => d.row.key), ['b', 'a']);
    assert.deepEqual(unlisted(new Map(), [a]), []);
});

test('a move takes one item to another place and keeps the rest in order', () => {
    const list = ['en', 'fr', 'de', 'ar'];
    assert.deepEqual(moved(list, 1, 0), ['fr', 'en', 'de', 'ar']);
    assert.deepEqual(moved(list, 0, 3), ['fr', 'de', 'ar', 'en']);
    assert.deepEqual(moved(list, 3, 1), ['en', 'ar', 'fr', 'de']);
    assert.deepEqual(list, ['en', 'fr', 'de', 'ar'], 'the list itself is left alone');
    for (const [from, to] of [[1, 1], [-1, 0], [0, -1], [0, 4], [4, 0]] as const) assert.equal(moved(list, from, to), null);
});

test('when a row goes, the one after it is next, else the one before', () => {
    assert.equal(neighbour(['a', 'b', 'c'], 'b'), 'c');
    assert.equal(neighbour(['a', 'b', 'c'], 'c'), 'b');
    assert.equal(neighbour(['a'], 'a'), null);
    assert.equal(neighbour(['a', 'b'], 'z'), null);
});
