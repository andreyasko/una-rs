'use client';

import { useParams } from 'next/navigation';
import { memo, useCallback, useEffect, useRef, useState } from 'react';
import { LanguageName, LanguageProgress } from '@/components/language-progress';
import { LoadError } from '@/components/load-error';
import { Badge, Button, Card, Field, Input, Loading, Notice, PageHeader, Select, TextLink } from '@/components/ui';
import { answered, api, failureOf, problemOf } from '@/lib/api';
import { humanize } from '@/lib/apps';
import { useConfirmed } from '@/lib/confirm';
import { useFocusOn } from '@/lib/focus';
import {
    CUSTOM,
    appendPage,
    clearedRow,
    countDelta,
    currentText,
    keepDrafts,
    neighbour,
    replay,
    savedRow,
    settleDraft,
    unlisted,
    withDraft,
    type Change,
    type MessageKey,
    type Unsaved,
} from '@/lib/key-rows';
import { directionTitle, fieldProblem, languageProblem, reasonFor, type AdminLanguage, type Direction, type KeyState } from '@/lib/languages';
import {
    fileIssueText,
    insertAt,
    isCustomName,
    messageIssue,
    missingForms,
    normalizeTag,
    pluralArguments,
    pluralFlawText,
    pluralPreview,
    pluralTemplate,
    readEntries,
    sizeIssue,
    splitRefusals,
    type Refusal,
} from '@/lib/messages';
import { useUnsavedGuard } from '@/lib/unsaved';
import { useLoad } from '@/lib/use-load';

/** Messages asked for at a time; "Load more" asks for the next ones. */
const PAGE = 50;
/** Refused entries listed after an import; the rest are counted. */
const MAX_REFUSALS_SHOWN = 200;
/** Where focus goes when the row that had it is gone. */
const SEARCH = 'keys-search';
const ADD_KEY = 'keys-add';
/** A character that takes no room: after a message's last line break, it makes the empty line count. */
const NO_WIDTH = String.fromCharCode(0x200b);

/** The ids of a row's controls. An editable key has only letters, digits, dots, hyphens and underscores. */
const boxOf = (key: string) => `message-${key}`;
const deleteOf = (key: string) => `delete-${key}`;

const STATES: { id: KeyState; title: string; empty: string }[] = [
    { id: 'all', title: 'All', empty: 'The site has no messages here.' },
    { id: 'missing', title: 'Missing', empty: 'Nothing is missing here: every message has this language’s words.' },
    { id: 'overridden', title: 'Changed', empty: 'The site hasn’t written or changed any wording here.' },
    { id: 'orphaned', title: 'Orphaned', empty: 'Nothing is left over.' },
];

function tagOf(param: string): string {
    try {
        return normalizeTag(decodeURIComponent(param));
    } catch {
        return normalizeTag(param);
    }
}

/**
 * One language's messages, as UNA's Studio → Polyglot → Keys: every key with
 * its English text and this language's, searched, narrowed and written a row
 * at a time, or all at once with a translator's file.
 */
export default function LanguagePage() {
    const params = useParams<{ locale: string }>();
    const locale = tagOf(params.locale);
    const { data, error, loading, reload, setData } = useLoad(() => answered(api.GET('/api/v1/admin/i18n/languages')));
    const language = data?.languages.find((l) => l.locale === locale);

    /** The header's count follows what a row just saved, without asking for the list again. */
    const count = useCallback(
        (delta: number) => {
            setData((all) => all && { ...all, languages: all.languages.map((l) => (l.locale === locale ? { ...l, translated: l.translated + delta } : l)) });
        },
        [locale, setData],
    );

    /**
     * The counts as una-rs has them now, after a file changed many at once.
     * If they can't be read, the ones on screen stay: the page, with what is
     * typed in it, is not taken down for a number.
     */
    const recount = useCallback(async () => {
        const fresh = await answered(api.GET('/api/v1/admin/i18n/languages'));
        if (fresh.data) setData(fresh.data);
    }, [setData]);

    if (!data) {
        if (!error) return <Loading />;
        return (
            <div className="space-y-3">
                <LoadError error={error instanceof TypeError ? { title: languageProblem(error) } : error} />
                <Button disabled={loading} onClick={() => void reload()}>Try again</Button>
            </div>
        );
    }
    if (!language) {
        return (
            <>
                <PageHeader title="Languages" actions={<TextLink href="/languages">All languages</TextLink>} />
                <Notice tone="error">The site has no language with the tag “{locale}”.</Notice>
            </>
        );
    }
    return <LanguageKeys key={locale} language={language} onCount={count} onImported={recount} />;
}

/** The rows on screen and the request that brought them. */
type Shown = {
    /** The number of the request for their first page: later pages join only the list they were asked for. */
    id: number;
    /** The filters these rows answer. */
    filter: string;
    rows: MessageKey[];
    next: string | null;
};

function LanguageKeys({ language, onCount, onImported }: { language: AdminLanguage; onCount: (delta: number) => void; onImported: () => Promise<void> }) {
    const locale = language.locale;
    const focusOn = useFocusOn();
    const modules = useLoad(() => answered(api.GET('/api/v1/admin/i18n/modules')));
    const reloadModules = modules.reload;
    const [search, setSearch] = useState('');
    const [q, setQ] = useState('');
    const [moduleName, setModuleName] = useState('');
    const [state, setState] = useState<KeyState>('all');
    /** Bumped to read the list again: after a file changed many rows at once, or to try again. */
    const [version, setVersion] = useState(0);
    const [shown, setShown] = useState<Shown | null>(null);
    const [loadFailed, setLoadFailed] = useState<{ filter: string; error: unknown } | null>(null);
    /** The list a next page is being read for, and what went wrong reading one. */
    const [moreFor, setMoreFor] = useState<number | null>(null);
    const [moreFailed, setMoreFailed] = useState<{ id: number; error: unknown } | null>(null);
    const [adding, setAdding] = useState(false);
    /**
     * Text typed and not saved, by key. It is kept here, not in the rows, so
     * it outlives them: a search, another tab or an import replaces the rows,
     * and what was typed stays with its key.
     */
    const [unsaved, setUnsaved] = useState<Unsaved>(() => new Map());

    /** The number of the latest request for a first page; an answer to an earlier one is dropped. */
    const request = useRef(0);
    /** Every row changed here, in order: an answer asked for before a change gets the later ones applied. */
    const changes = useRef<Change[]>([]);
    /** The rows on screen, for callbacks that mustn't change with every one of them. */
    const listed = useRef<MessageKey[]>([]);
    /** The message being written when the rows were replaced, to go on writing it where it is now. */
    const writing = useRef<{ id: string; start: number; end: number } | null>(null);

    // Typing asks una-rs once it pauses.
    useEffect(() => {
        const timer = setTimeout(() => setQ(search.trim()), 300);
        return () => clearTimeout(timer);
    }, [search]);

    const fetchPage = useCallback(
        (cursor?: string) =>
            api.GET('/api/v1/admin/i18n/keys', {
                params: { query: { locale, q: q || undefined, module: moduleName || undefined, state, cursor, limit: PAGE } },
            }),
        [locale, q, moduleName, state],
    );
    const filter = [q, moduleName, state, version].join('\n');

    /** New rows on screen: drafts stay with their keys, and a message being written keeps its caret. */
    const show = useCallback((rows: MessageKey[]) => {
        setUnsaved((all) => keepDrafts(all, rows));
        const box = document.activeElement;
        if (box instanceof HTMLTextAreaElement && box.id.startsWith('message-')) writing.current = { id: box.id, start: box.selectionStart, end: box.selectionEnd };
    }, []);

    useEffect(() => {
        const id = ++request.current;
        const since = changes.current.length;
        fetchPage().then(
            (result) => {
                if (request.current !== id) return;
                const failure = failureOf(result);
                if (failure || !result.data) {
                    // What was on screen stays there.
                    setLoadFailed({ filter, error: failure ?? {} });
                    return;
                }
                const rows = replay(result.data.items, changes.current.slice(since));
                setLoadFailed(null);
                setShown({ id, filter, rows, next: result.data.next_cursor });
                show(rows);
            },
            (e: unknown) => {
                if (request.current === id) setLoadFailed({ filter, error: e });
            },
        );
    }, [fetchPage, filter, show]);

    useEffect(() => {
        listed.current = shown?.rows ?? [];
        // A row may have been drawn anew, in another place: writing goes on in it.
        const was = writing.current;
        writing.current = null;
        if (!was) return;
        const box = document.getElementById(was.id);
        if (box instanceof HTMLTextAreaElement && document.activeElement !== box) {
            box.focus();
            box.setSelectionRange(was.start, was.end);
        }
    }, [shown]);

    const current = shown?.filter === filter;
    const failed = loadFailed?.filter === filter ? loadFailed.error : null;
    const loading = !current && !failed;

    const loadMore = async () => {
        if (!shown?.next || !current || moreFor === shown.id) return;
        const id = shown.id;
        const since = changes.current.length;
        setMoreFor(id);
        setMoreFailed(null);
        try {
            const result = await fetchPage(shown.next);
            const failure = failureOf(result);
            if (failure || !result.data) {
                setMoreFailed({ id, error: failure ?? {} });
                return;
            }
            const page = replay(result.data.items, changes.current.slice(since));
            const next = result.data.next_cursor;
            // Only onto the list it was asked for: the same filters chosen again are another list, read from its start.
            setShown((now) => (now && now.id === id ? { ...now, rows: appendPage(now.rows, page), next } : now));
            show(page);
        } catch (e) {
            setMoreFailed({ id, error: e });
        } finally {
            setMoreFor((now) => (now === id ? null : now));
        }
    };

    const draft = useCallback((row: MessageKey, text: string | null) => setUnsaved((all) => withDraft(all, row, text)), []);

    /**
     * A row saved, reset or deleted: it changes in place, wherever it is
     * drawn, and the header's count with it. `sent` is the text a save
     * stored; text typed since stays unsaved.
     */
    const change = useCallback(
        (key: string, next: MessageKey | null, delta: number, sent?: string) => {
            changes.current.push({ key, next });
            setShown((now) => now && { ...now, rows: replay(now.rows, [{ key, next }]) });
            setUnsaved((all) => settleDraft(all, key, next, sent));
            if (delta) onCount(delta);
            // The module list counts the site's own keys.
            if (key.startsWith(`${CUSTOM}.`) && next?.message == null) void reloadModules();
            if (!next) {
                // Its row is gone: on to the one that takes its place.
                const to = neighbour(listed.current.map((r) => r.key), key);
                focusOn(...(to ? [deleteOf(to), boxOf(to)] : []), SEARCH);
            }
        },
        [onCount, reloadModules, focusOn],
    );

    /** A row that was shown only for its unsaved text has none left, and is gone. */
    const gone = useCallback(() => focusOn(SEARCH), [focusOn]);
    // As one text, so a row isn't drawn again when the language is read again. A server from before plurals lists none.
    const forms = (language.plural_forms ?? ['other']).join(' ');

    const added = (row: MessageKey) => {
        setAdding(false);
        changes.current.push({ key: row.key, next: row });
        setShown((now) => now && { ...now, rows: now.rows.some((r) => r.key === row.key) ? replay(now.rows, [{ key: row.key, next: row }]) : [row, ...now.rows] });
        void reloadModules();
        focusOn(boxOf(row.key), ADD_KEY);
    };

    const rows = shown?.rows ?? [];
    const apart = unlisted(unsaved, rows);
    const filtered = q !== '' || moduleName !== '';
    const isEnglish = locale === 'en';
    const more = shown !== null && moreFor === shown.id;
    const moreError = shown !== null && moreFailed?.id === shown.id ? moreFailed.error : null;

    useUnsavedGuard(
        unsaved.size > 0,
        unsaved.size === 1 ? 'One message has text that isn’t saved. Leave without saving it?' : `${unsaved.size.toLocaleString()} messages have text that isn’t saved. Leave without saving them?`,
    );

    return (
        <>
            <PageHeader
                title={language.title}
                titleLang={language.locale}
                description={[language.locale, directionTitle(language.direction), language.enabled ? 'Served' : 'Not served', ...(language.default ? ['The default language'] : [])].join(' · ')}
                actions={<TextLink href="/languages">All languages</TextLink>}
            />
            <Tools
                language={language}
                adding={adding}
                onAdd={() => setAdding(true)}
                onImported={() => {
                    setVersion((v) => v + 1);
                    void onImported();
                    void reloadModules();
                }}
            />
            {adding && (
                <AddKey
                    language={language}
                    onAdded={added}
                    onCancel={() => {
                        setAdding(false);
                        focusOn(ADD_KEY);
                    }}
                />
            )}

            <div className="mb-3 flex flex-wrap items-end gap-3">
                <div className="min-w-56 flex-1">
                    <Field label="Search">
                        <Input id={SEARCH} type="search" value={search} maxLength={200} placeholder="A key, or words of a message" onChange={(e) => setSearch(e.target.value)} />
                    </Field>
                </div>
                <div className="w-56">
                    <Field label="Module">
                        <Select value={moduleName} onChange={(e) => setModuleName(e.target.value)}>
                            <option value="">All modules</option>
                            {modules.data?.map((m) => (
                                <option key={m.module} value={m.module}>
                                    {m.module === CUSTOM ? 'Your own keys' : humanize(m.module)} ({m.keys.toLocaleString()})
                                </option>
                            ))}
                        </Select>
                    </Field>
                </div>
                <div role="group" aria-label="Which messages" className="flex flex-wrap gap-1">
                    {STATES.map((s) => (
                        <Button key={s.id} tone={state === s.id ? 'primary' : 'plain'} aria-pressed={state === s.id} onClick={() => setState(s.id)}>
                            {s.title}
                        </Button>
                    ))}
                </div>
            </div>
            {state === 'orphaned' && (
                <p className="mb-3 text-sm text-muted text-pretty">Wording stored for keys the site no longer has, after an update renamed or dropped them. Nothing shows it, and it can be deleted.</p>
            )}

            {apart.length > 0 && (
                <section aria-labelledby="keys-unsaved" className="mb-4">
                    <h2 id="keys-unsaved" className="text-sm font-semibold">Unsaved</h2>
                    <p className="mt-0.5 mb-2 text-sm text-muted text-pretty">
                        {apart.length === 1 ? 'This message has' : 'These messages have'} text you haven’t saved, and the list below doesn’t show {apart.length === 1 ? 'it' : 'them'} now.{' '}
                        {apart.length === 1 ? 'It stays' : 'They stay'} here until you save or discard {apart.length === 1 ? 'it' : 'them'}.
                    </p>
                    <ul className="divide-y divide-line rounded-lg border border-line bg-panel">
                        {apart.map(({ row, text }) => (
                            <KeyRow key={row.key} row={row} draft={text} apart title={language.title} direction={language.direction} forms={forms} onDraft={draft} onChange={change} onGone={gone} />
                        ))}
                    </ul>
                </section>
            )}

            {failed ? (
                <div className="mb-3 space-y-2">
                    <Notice tone="error">
                        {languageProblem(failed)}
                        {shown ? ' What’s below is from before.' : ''}
                    </Notice>
                    <Button onClick={() => setVersion((v) => v + 1)}>Try again</Button>
                </div>
            ) : null}
            {!shown ? (
                failed ? null : <Loading />
            ) : rows.length === 0 && !shown.next ? (
                loading ? (
                    <Loading />
                ) : current ? (
                    <p className="text-sm text-muted">{filtered ? 'No message matches.' : STATES.find((s) => s.id === state)?.empty}</p>
                ) : null
            ) : (
                <div className="space-y-3">
                    <ul aria-busy={loading} className={`divide-y divide-line rounded-lg border border-line bg-panel transition-opacity ${current ? '' : 'opacity-60'}`}>
                        <li aria-hidden="true" className="hidden gap-4 px-4 py-2 text-xs font-medium text-muted lg:grid lg:grid-cols-2">
                            <span>{isEnglish ? 'Key and built-in text' : 'Key and English text'}</span>
                            <span>{isEnglish ? 'The site’s text' : <LanguageName language={language} />}</span>
                        </li>
                        {rows.map((row) => (
                            <KeyRow key={row.key} row={row} draft={unsaved.get(row.key)?.text} title={language.title} direction={language.direction} forms={forms} onDraft={draft} onChange={change} onGone={gone} />
                        ))}
                    </ul>
                    {moreError ? <Notice tone="error">{languageProblem(moreError)}</Notice> : null}
                    <div className="flex flex-wrap items-center gap-3">
                        {shown.next && current && (
                            <Button onClick={() => void loadMore()} disabled={more}>
                                {more ? 'Loading…' : 'Load more'}
                            </Button>
                        )}
                        <p className="text-xs text-muted tabular-nums">
                            {rows.length.toLocaleString()} shown{shown.next ? '' : ', all there are'}. Cmd or Ctrl+Enter saves the message you’re writing.
                        </p>
                    </div>
                </div>
            )}
        </>
    );
}

/** Saves `data` as a file the browser downloads. */
function saveFile(name: string, data: unknown) {
    const url = URL.createObjectURL(new Blob([JSON.stringify(data, null, 2) + '\n'], { type: 'application/json' }));
    const link = document.createElement('a');
    link.href = url;
    link.download = name;
    document.body.append(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/** The progress of a language and what's done with all of its messages at once: the translator's file out and in, and keys of the site's own. */
function Tools({ language, adding, onAdd, onImported }: { language: AdminLanguage; adding: boolean; onAdd: () => void; onImported: () => void }) {
    const confirmed = useConfirmed();
    const picker = useRef<HTMLInputElement>(null);
    const [busy, setBusy] = useState(false);
    const [failed, setFailed] = useState('');
    const [note, setNote] = useState('');
    /** Entries of the last file una-rs refused, each under its key. */
    const [refused, setRefused] = useState<Refusal[]>([]);
    const path = { locale: language.locale };

    const start = () => {
        setBusy(true);
        setFailed('');
        setNote('');
        setRefused([]);
    };

    const exportFile = async (missing: boolean) => {
        start();
        try {
            const result = await api.GET('/api/v1/admin/i18n/languages/{locale}/export', { params: { path, query: missing ? { missing: true } : {} } });
            const failure = failureOf(result);
            if (failure || !result.data) setFailed(languageProblem(failure ?? {}));
            else if (Object.keys(result.data).length === 0) setNote(missing ? 'Nothing is missing: every message has this language’s words.' : 'This language has no words of its own yet, so there’s nothing to export.');
            else saveFile(missing ? `${language.locale}.missing.json` : `${language.locale}.json`, result.data);
        } catch (e) {
            setFailed(languageProblem(e));
        } finally {
            setBusy(false);
        }
    };

    const importFile = async (file: File) => {
        start();
        try {
            // Too large to send is said before the file is read.
            const tooLarge = sizeIssue(file.size);
            if (tooLarge) {
                setFailed(fileIssueText(tooLarge));
                return;
            }
            const read = readEntries(await file.text());
            if ('issue' in read) {
                setFailed(fileIssueText(read.issue));
                return;
            }
            if (!window.confirm(`Store ${read.count.toLocaleString()} ${read.count === 1 ? 'message' : 'messages'} from ${file.name} as ${language.title}? They replace what the site has for those keys.`)) return;
            const result = await confirmed(() => api.PUT('/api/v1/admin/i18n/languages/{locale}/import', { params: { path }, body: read.entries }));
            const failure = failureOf(result);
            if (failure) {
                // What's wrong with the file as a whole is one thing to say; what's wrong with its entries is a list.
                const { whole, entries } = splitRefusals(problemOf(failure)?.errors ?? []);
                setRefused(entries);
                if (whole.length) setFailed(`Nothing was stored. ${whole.map(reasonFor).join(' ')}`);
                else if (!entries.length) setFailed(`Nothing was stored. ${languageProblem(failure)}`);
            } else if (result.data) {
                const { set, removed, unchanged } = result.data;
                setNote(
                    `${set.toLocaleString()} stored, ${removed.toLocaleString()} put back to the built-in text, ${unchanged.toLocaleString()} already as the file has ${unchanged === 1 ? 'it' : 'them'}.`,
                );
                onImported();
            } else {
                // Stored, though the answer didn't say how much: the list is read again all the same.
                setNote('The file is stored.');
                onImported();
            }
        } catch (e) {
            setFailed(languageProblem(e));
        } finally {
            setBusy(false);
        }
    };

    return (
        <Card className="mb-4 space-y-3">
            <div className="flex flex-wrap items-end justify-between gap-4">
                <LanguageProgress title={language.title} translated={language.translated} total={language.total} className="max-w-md min-w-56 flex-1" />
                <div className="flex flex-wrap gap-2">
                    <Button disabled={busy} onClick={() => void exportFile(false)}>Export</Button>
                    <Button disabled={busy} onClick={() => void exportFile(true)}>Export what’s missing</Button>
                    <Button disabled={busy} onClick={() => picker.current?.click()}>Import</Button>
                    <Button id={ADD_KEY} disabled={adding} onClick={onAdd}>Add a key</Button>
                    <input
                        ref={picker}
                        type="file"
                        accept="application/json,.json"
                        hidden
                        aria-label={`A file of messages in ${language.title}`}
                        onChange={(e) => {
                            const file = e.target.files?.[0];
                            // The same file can be chosen again after it's corrected.
                            e.target.value = '';
                            if (file) void importFile(file);
                        }}
                    />
                </div>
            </div>
            {failed ? <Notice tone="error">{failed}</Notice> : null}
            {note ? <Notice tone="ok">{note}</Notice> : null}
            {refused.length > 0 && (
                <Notice tone="error">
                    <p>
                        {failed ? '' : 'Nothing was stored: '}
                        {refused.length === 1 ? 'one entry needs' : `${refused.length.toLocaleString()} entries need`} a change. Correct the file and import it again.
                    </p>
                    <ul className="mt-2 max-h-72 space-y-1 overflow-y-auto">
                        {refused.slice(0, MAX_REFUSALS_SHOWN).map((refusal, i) => (
                            <li key={i}>
                                <code className="font-mono text-xs break-all">{refusal.field}</code>: {entryRefusal(refusal)}
                            </li>
                        ))}
                    </ul>
                    {refused.length > MAX_REFUSALS_SHOWN && <p className="mt-2">And {(refused.length - MAX_REFUSALS_SHOWN).toLocaleString()} more.</p>}
                </Notice>
            )}
        </Card>
    );
}

/** Why an entry of a file was refused. Which argument is wrong, or what about a plural, is in una-rs's own words, which name it. */
function entryRefusal(refusal: Refusal): string {
    if (refusal.code === 'unknown_argument' || refusal.code === 'invalid_plural') return refusal.message.replace(/`/g, '');
    // The entry's key is its `field`; what is wrong is a message's or a key's.
    return reasonFor({ ...refusal, field: 'message' });
}

function AddKey({ language, onAdded, onCancel }: { language: AdminLanguage; onAdded: (row: MessageKey) => void; onCancel: () => void }) {
    const confirmed = useConfirmed();
    const [name, setName] = useState('');
    const [message, setMessage] = useState('');
    const [failed, setFailed] = useState<unknown>(null);
    const [taken, setTaken] = useState(false);
    const [busy, setBusy] = useState(false);
    const locale = language.locale;
    const key = `${CUSTOM}.${name}`;
    const shaped = isCustomName(name);
    const issue = message.trim() === '' ? null : messageIssue(message, []);

    const add = async (event: React.FormEvent) => {
        event.preventDefault();
        if (!shaped || issue || message.trim() === '') return;
        setBusy(true);
        setFailed(null);
        setTaken(false);
        try {
            // Saving a key the language already words would replace its text unseen.
            const existing = await api.GET('/api/v1/admin/i18n/keys', { params: { query: { locale, q: key, module: CUSTOM, limit: 100 } } });
            const unread = failureOf(existing);
            if (unread || !existing.data) {
                setFailed(unread ?? {});
                return;
            }
            const found = existing.data.items.find((item) => item.key === key);
            if (found && found.message !== null) {
                setTaken(true);
                return;
            }
            const result = await confirmed(() => api.PUT('/api/v1/admin/i18n/{locale}/{key}', { params: { path: { locale, key } }, body: { message } }));
            const failure = failureOf(result);
            if (failure) setFailed(failure);
            else if (!result.data) setFailed({ title: 'The server didn’t say what it stored. Search for the key before adding it again.' });
            else {
                onAdded({
                    locale,
                    key,
                    module: CUSTOM,
                    arguments: [],
                    english: found?.english ?? (locale === 'en' ? result.data.message : null),
                    builtin: null,
                    message: result.data.message,
                    source: result.data.source,
                    updated_at: result.data.updated_at,
                    editable: true,
                    orphaned: false,
                    stale: false,
                });
            }
        } catch (e) {
            setFailed(e);
        } finally {
            setBusy(false);
        }
    };

    const nameError = taken
        ? `${language.title} already has this key. Find it in the list to change its text.`
        : (fieldProblem(failed, 'key') ?? (name !== '' && !shaped ? 'Up to 193 letters, digits, dots, hyphens and underscores, without spaces.' : undefined));
    const messageError = fieldProblem(failed, 'message') ?? (issue ? 'A key of your own takes no arguments. Write a brace itself as {{.' : undefined);
    const other = failed && !fieldProblem(failed, 'key') && !fieldProblem(failed, 'message') ? languageProblem(failed) : null;

    return (
        <Card className="mb-4">
            <form onSubmit={(e) => void add(e)} className="grid gap-4 sm:grid-cols-2">
                <p className="text-sm text-muted text-pretty sm:col-span-2">
                    Your own keys hold the titles of the pages, blocks and menu items you make: name one there as the title’s key, then write its text here in each language.
                </p>
                <Field label="Name" hint={`Saved as ${CUSTOM}.${name || 'name'}`} error={nameError}>
                    <Input
                        value={name}
                        required
                        autoFocus
                        maxLength={193}
                        autoCapitalize="none"
                        autoCorrect="off"
                        spellCheck={false}
                        placeholder="about.title"
                        className="font-mono"
                        onChange={(e) => {
                            setTaken(false);
                            setName(e.target.value);
                        }}
                    />
                </Field>
                <Field label={`Text in ${language.title}`} error={messageError}>
                    <Input value={message} required maxLength={10000} lang={locale} dir={language.direction} onChange={(e) => setMessage(e.target.value)} />
                </Field>
                {other ? <div className="sm:col-span-2"><Notice tone="error">{other}</Notice></div> : null}
                <div className="flex gap-2 sm:col-span-2">
                    <Button type="submit" tone="primary" disabled={busy || !shaped || !!issue || message.trim() === ''}>Add key</Button>
                    <Button type="button" onClick={onCancel}>Cancel</Button>
                </div>
            </form>
        </Card>
    );
}

/** The text of a message and the box that grows with it share these, so the box is as tall as its text. */
const TEXT = 'col-start-1 row-start-1 w-full min-w-0 rounded-lg px-3 py-2 text-base leading-5 sm:text-sm sm:leading-5';

/** `{a}, {b}` for the arguments named. */
function braced(names: string[]): string {
    return names.map((name) => `{${name}}`).join(', ');
}

/** `“few” or “many”` for the forms named. */
function formsNamed(forms: string[]): string {
    const named = forms.map((form) => `“${form}”`);
    return named.length > 1 ? `${named.slice(0, -1).join(', ')} or ${named[named.length - 1]}` : (named[0] ?? '');
}

/** The chips that put an argument or a plural into a message. */
const CHIP = 'rounded-md bg-black/5 px-1.5 py-0.5 font-mono text-xs text-ink hover:bg-black/10 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent dark:bg-white/10 dark:hover:bg-white/20';

/**
 * One message: its key and English text, and this language's text to write.
 * What is typed and not saved is `draft`, kept by the page, so it is still
 * there when the row is drawn again or elsewhere; a row drawn `apart` is
 * shown only for its draft. Rows are told apart by what they are given, so
 * typing in one doesn't redraw the others.
 */
const KeyRow = memo(function KeyRow({ row, draft, apart = false, title, direction, forms, onDraft, onChange, onGone }: {
    row: MessageKey;
    draft: string | undefined;
    apart?: boolean;
    /** The language's name and direction, apart from its counts, which change with every save. */
    title: string;
    direction: Direction;
    /** The forms the language's plurals have by una-rs's rules, as one text (`one few many other`): the same for every row and every save. */
    forms: string;
    onDraft: (row: MessageKey, text: string | null) => void;
    onChange: (key: string, next: MessageKey | null, delta: number, sent?: string) => void;
    onGone: () => void;
}) {
    const confirmed = useConfirmed();
    const area = useRef<HTMLTextAreaElement>(null);
    /** Where the caret goes once an inserted argument is drawn. */
    const caret = useRef<number | null>(null);
    /** The text in the box now, for a save to see what was typed while it was on its way. */
    const typed = useRef('');
    const [failed, setFailed] = useState<unknown>(null);
    const [saved, setSaved] = useState(false);
    const [busy, setBusy] = useState(false);

    const locale = row.locale;
    const current = currentText(row);
    const value = draft ?? current;
    const dirty = value !== current;
    const custom = row.module === CUSTOM;
    const issue = row.editable && value.trim() !== '' ? messageIssue(value, row.arguments) : null;
    const savable = row.editable && dirty && value.trim() !== '' && !issue && !busy;
    const id = boxOf(row.key);
    const saveId = `save-${row.key}`;
    // Taking the site's wording away: a key of its own is gone, a built-in text comes back, anything else is left unwritten.
    const removal = custom ? 'Delete' : row.builtin !== null ? 'Reset' : 'Clear';

    useEffect(() => {
        typed.current = value;
        // Once an inserted argument is in the box, writing goes on after it.
        if (caret.current === null) return;
        area.current?.focus();
        area.current?.setSelectionRange(caret.current, caret.current);
        caret.current = null;
    });

    const edit = (text: string) => {
        onDraft(row, text);
        setSaved(false);
        setFailed(null);
        // Typed back to what the language has: nothing is unsaved, and a row shown only for that goes.
        if (apart && text === current) onGone();
    };

    /** The row stays where work goes on, unless it was here only for the draft that is now done. */
    const settle = (leaves: boolean) => {
        if (leaves) onGone();
        else area.current?.focus();
    };

    const save = async () => {
        if (!savable) return;
        const sent = value;
        setBusy(true);
        setFailed(null);
        try {
            const result = await confirmed(() => api.PUT('/api/v1/admin/i18n/{locale}/{key}', { params: { path: { locale, key: row.key } }, body: { message: sent } }));
            const failure = failureOf(result);
            if (failure) {
                setFailed(failure);
                return;
            }
            // 204: the text is the language's built-in one, and the site's wording is gone.
            const reset = result.response.status === 204;
            if (!reset && !result.data) {
                setFailed({ title: 'The server didn’t say what it stored. Search for the message to see what it has.' });
                return;
            }
            const next = savedRow(row, reset ? null : (result.data ?? null));
            // Text typed while the save was on its way is newer than what was stored, and stays unsaved.
            const typedOn = typed.current !== sent;
            onChange(row.key, next, countDelta(row, next), sent);
            setSaved(true);
            if (apart && !typedOn) onGone();
            else if (document.activeElement?.id === saveId) area.current?.focus();
        } catch (e) {
            setFailed(e);
        } finally {
            setBusy(false);
        }
    };

    const remove = async () => {
        const question = row.orphaned
            ? `Delete the wording left over for “${row.key}”? Nothing shows it.`
            : custom
                ? `Delete the ${title} text of “${row.key}”?`
                : `Remove the site’s wording of “${row.key}”? ${row.builtin !== null ? 'The built-in text shows again.' : `The message goes back to having no ${title} text.`}`;
        if (!window.confirm(question)) return;
        setBusy(true);
        setFailed(null);
        setSaved(false);
        try {
            // By key in the query: an orphan's key may be one a path can't carry, such as `..`.
            const result = await confirmed(() => api.DELETE('/api/v1/admin/i18n/{locale}', { params: { path: { locale }, query: { key: row.key } } }));
            const failure = failureOf(result);
            if (failure) {
                setFailed(failure);
                return;
            }
            if (row.orphaned) onChange(row.key, null, 0);
            else {
                const next = clearedRow(row);
                onChange(row.key, next, countDelta(row, next));
                // The button that was pressed is gone with the wording.
                settle(apart && typed.current === currentText(next));
            }
        } catch (e) {
            setFailed(e);
        } finally {
            setBusy(false);
        }
    };

    const discard = () => {
        onDraft(row, null);
        setFailed(null);
        settle(apart);
    };

    const insert = (text: string) => {
        const box = area.current;
        const start = box?.selectionStart ?? value.length;
        const next = insertAt(value, text, start, box?.selectionEnd ?? start);
        caret.current = next.caret;
        edit(next.text);
    };

    const issueText = !issue
        ? null
        : issue.kind === 'broken'
            ? 'A { here doesn’t open an argument. Write an argument as {name}, and a brace itself as {{.'
            : issue.kind === 'plural'
                ? pluralFlawText(issue.flaw)
                : custom
                    ? 'A key of your own takes no arguments. Write a brace itself as {{.'
                    : `${braced(issue.names)} ${issue.names.length === 1 ? 'isn’t an argument' : 'aren’t arguments'} of this message. It takes ${row.arguments.length ? braced(row.arguments) : 'none'}.`;
    const failedText = failed ? (fieldProblem(failed, 'message') ?? fieldProblem(failed, 'key') ?? languageProblem(failed)) : null;
    // A plural una-rs would take: the forms it lacks for this language, and how it reads.
    const counted = row.editable && !issue && value.includes('plural');
    const languageForms = forms.split(' ');
    const lacking = counted ? missingForms(value, languageForms, locale) : [];
    const preview = counted ? pluralPreview(value, locale) : null;
    // A plural is offered for the arguments English counts by; another is still written by hand.
    const countedBy = pluralArguments(row.english).filter((name) => row.arguments.includes(name));

    return (
        <li className="grid gap-x-4 gap-y-2 px-4 py-3 lg:grid-cols-2">
            <div className="min-w-0">
                <div className="flex flex-wrap items-center gap-1.5">
                    <label htmlFor={row.editable ? id : undefined} className="font-mono text-xs break-all text-ink-strong">
                        {row.key}
                    </label>
                    {dirty && <Badge>Unsaved</Badge>}
                    {row.message !== null && row.builtin !== null && <Badge>Changed</Badge>}
                    {row.stale && <Badge tone="warn">Out of date</Badge>}
                    {row.orphaned && <Badge>Orphaned</Badge>}
                </div>
                {row.english !== null ? (
                    <p lang="en" dir="ltr" className="mt-1 text-sm whitespace-pre-wrap break-words text-muted">{row.english}</p>
                ) : (
                    <p className="mt-1 text-sm text-muted italic">No English text.</p>
                )}
            </div>
            <div className="min-w-0 space-y-1.5">
                {row.editable ? (
                    <>
                        <div className="grid">
                            <textarea
                                ref={area}
                                id={id}
                                rows={1}
                                lang={locale}
                                dir={direction}
                                value={value}
                                maxLength={10000}
                                aria-invalid={issueText || failedText ? true : undefined}
                                aria-describedby={`${id}-status`}
                                className={`${TEXT} field resize-none overflow-hidden`}
                                onChange={(e) => edit(e.target.value)}
                                onKeyDown={(e) => {
                                    if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) {
                                        e.preventDefault();
                                        void save();
                                    }
                                }}
                            />
                            {value === '' ? (
                                // Studio's own words, so left to right whatever the language: on the side its text starts from.
                                <div aria-hidden="true" lang="en" dir="ltr" className={`${TEXT} pointer-events-none text-gray-500 dark:text-gray-400 ${direction === 'rtl' ? 'text-right' : 'text-left'}`}>
                                    Not written in <bdi lang={locale}>{title}</bdi> yet
                                </div>
                            ) : (
                                // The same text, unseen, gives the box its height.
                                <div aria-hidden="true" lang={locale} dir={direction} className={`${TEXT} invisible whitespace-pre-wrap break-words`}>
                                    {value + NO_WIDTH}
                                </div>
                            )}
                        </div>
                        <div className="flex flex-wrap items-center gap-1.5">
                            <Button id={saveId} size="mini" tone="primary" disabled={!savable} onClick={() => void save()} aria-label={`Save ${row.key}`}>Save</Button>
                            {dirty && (
                                <Button size="mini" disabled={busy} onClick={discard} aria-label={`Discard what’s typed for ${row.key}`}>Discard</Button>
                            )}
                            {row.message !== null && (
                                <Button size="mini" tone={custom ? 'danger' : 'plain'} disabled={busy} onClick={() => void remove()} aria-label={`${removal} ${row.key}`}>
                                    {removal}
                                </Button>
                            )}
                            {row.arguments.length > 0 && (
                                <span className="flex flex-wrap items-center gap-1 pl-1 text-xs text-muted">
                                    Insert
                                    {row.arguments.map((name) => (
                                        <button key={name} type="button" onClick={() => insert(`{${name}}`)} aria-label={`Insert the argument ${name}`} className={CHIP}>
                                            {`{${name}}`}
                                        </button>
                                    ))}
                                </span>
                            )}
                            {countedBy.length > 0 && (
                                <span className="flex flex-wrap items-center gap-1 pl-1 text-xs text-muted">
                                    Plural for
                                    {countedBy.map((name) => (
                                        <button
                                            key={name}
                                            type="button"
                                            onClick={() => insert(pluralTemplate(name, languageForms))}
                                            aria-label={`Insert a plural for the number in ${name}, with the forms ${title} uses`}
                                            title={pluralTemplate(name, languageForms)}
                                            className={CHIP}
                                        >
                                            {name}
                                        </button>
                                    ))}
                                </span>
                            )}
                        </div>
                        <div id={`${id}-status`} className="text-xs text-pretty">
                            {value === '' && <span className="sr-only">Not written in {title} yet. </span>}
                            {failedText ? (
                                <p role="alert" className="text-danger italic">{failedText}</p>
                            ) : issueText ? (
                                <p className="text-danger italic">{issueText}</p>
                            ) : saved && !dirty ? (
                                <p role="status" className="text-ok">Saved.</p>
                            ) : saved ? (
                                <p role="status" className="text-muted">Saved. What you typed since isn’t saved yet.</p>
                            ) : null}
                            {lacking.map((plural, i) => (
                                // By place: one argument may have two plurals.
                                <p key={i} className="mt-1 text-muted">
                                    The plural for {`{${plural.name}}`} has no form {formsNamed(plural.forms)}, which <bdi lang={locale}>{title}</bdi> uses. Those numbers read as “other” does.
                                </p>
                            ))}
                            {locale !== 'en' && row.message !== null && row.builtin !== null && (
                                <p className="mt-1 whitespace-pre-wrap break-words text-muted">
                                    Built in: <bdi lang={locale}>{row.builtin}</bdi>
                                </p>
                            )}
                        </div>
                        {preview && (
                            <div className="text-xs text-muted">
                                <p id={`${id}-preview`}>How a browser words it with a number. Emails and pushes follow the server’s rules, which differ for a few languages.</p>
                                <ul aria-labelledby={`${id}-preview`} className="mt-0.5 space-y-0.5">
                                    {preview.map((sample) => (
                                        <li key={sample.number} className="flex gap-2">
                                            <span className="w-14 shrink-0 text-end font-mono tabular-nums">{sample.number.toLocaleString('en')}</span>
                                            <bdi lang={locale} dir={direction} className="min-w-0 break-words text-ink">{sample.text}</bdi>
                                        </li>
                                    ))}
                                </ul>
                            </div>
                        )}
                    </>
                ) : (
                    <>
                        <p lang={locale} dir={direction} className="rounded-lg bg-black/5 px-3 py-2 text-sm whitespace-pre-wrap break-words dark:bg-white/5">
                            {current || (
                                <span lang="en" dir="ltr" className="text-muted italic">
                                    No <bdi lang={locale}>{title}</bdi> text.
                                </span>
                            )}
                        </p>
                        {row.orphaned ? (
                            <div className="flex flex-wrap items-center gap-2">
                                <Button id={deleteOf(row.key)} size="mini" tone="danger" disabled={busy} onClick={() => void remove()} aria-label={`Delete ${row.key}`}>Delete</Button>
                                {failedText ? <p role="alert" className="text-xs text-danger italic">{failedText}</p> : null}
                            </div>
                        ) : row.module === 'fields' ? (
                            <p className="text-xs text-muted">
                                A profile field’s label. Change it in <TextLink href="/forms">Forms</TextLink>, with the field.
                            </p>
                        ) : (
                            <p className="text-xs text-muted">{row.module ? `${humanize(row.module)} words this one. Change it where it was made.` : 'It’s changed where it was made.'}</p>
                        )}
                    </>
                )}
            </div>
        </li>
    );
});
