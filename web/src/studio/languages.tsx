/**
 * Studio > Languages (`studio.appearance`): the site's languages and its
 * own words in each, on one page.
 *
 * - The languages (`listAdminLanguages`): each with how much of it is
 *   worded, its plural forms, whether the site serves it and whether it is
 *   the default; switched on and off (`updateLanguage`), renamed, made the
 *   default (`site.default_locale`, saved with the rest of the `site`
 *   group as Configuration saves it), put in order by its handle
 *   (`orderLanguages`, reorder.tsx's three ways), added (`addLanguage`)
 *   and deleted (`deleteLanguage`, not a built-in one nor the default).
 * - The words of one language (`listMessageKeys`): every key, searched by
 *   its name or what it says, narrowed by module or to what is left to
 *   translate, changed here, or left over; each with what the server ships
 *   (and English) beside what this site says, saved one at a time
 *   (`setMessageOverride`) or put back (`deleteMessageOverride`). A plural
 *   shows the forms the language has, and a template of them to start
 *   from. The site's own keys (`custom.…`) are added here, and left-over
 *   messages deleted. A whole language goes out as a file
 *   (`exportMessages`, all of it or what it lacks) and comes back
 *   (`importMessages`): all of it or none, the refused entries listed with
 *   una-rs's words.
 *
 * Typed words not yet saved are guarded when leaving (unsaved.ts).
 */
import { createEffect, createMemo, createSignal, For, onCleanup, Show } from 'solid-js';
import { useNavigate } from '../app/router';
import type { JSX } from '@solidjs/web';
import { get, Problem, type Schemas, type SettingsGroupInfo } from '../app/api';
import { send } from '../app/send';
import { has, t } from '../app/i18n';
import { notify } from '../app/notify';
import { fieldText, problemText } from '../app/problems';
import { may } from './access';
import { me } from '../app/session';
import { focusInvalid, FormDialog, TextField } from './dialogs';
import { load, ProblemNote, Waiting } from './load';
import { afterHalf, announce, dragged, MoveHandle, MoveHow, refocus } from './reorder';
import { findPlural, missingForms, pluralTemplate } from './plurals';
import { keepOnStay, useUnsaved } from './unsaved';
import './languages.css';

type Languages = Schemas['AdminLanguages'];
type Language = Schemas['AdminLanguage'];
type Key = Schemas['MessageKey'];
type ModuleKeys = Schemas['ModuleKeys'];
type Page<T> = { items: T[]; next_cursor: string | null };

const PAGE = 50;
/** What una-rs takes in one import: `MAX_IMPORT_ENTRIES`, and a body of `http.body_limit_bytes` as shipped. */
const MOST_ENTRIES = 5000;
const MOST_BYTES = 2 * 1024 * 1024;
type KeyState = 'all' | 'missing' | 'overridden' | 'orphaned';

/** Saves `blob` as a file the browser downloads. */
function download(name: string, data: unknown) {
    const url = URL.createObjectURL(new Blob([JSON.stringify(data, null, 2) + '\n'], { type: 'application/json' }));
    const a = document.createElement('a');
    a.href = url;
    a.download = name;
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 2000);
}

const moduleWords = (m: string) => (m === 'custom' ? t('web.studio.languages.custom') : has(`web.studio.module.${m}`) ? t(`web.studio.module.${m}`) : m);

export function Languages(props: { locale?: string }): JSX.Element {
    const languages = load(() => get<Languages>('/admin/i18n/languages'));
    const navigate = useNavigate();
    // The editor's language: the path's, else the default.
    const current = createMemo(() => {
        const all = languages.data()?.languages ?? [];
        return all.find((l) => l.locale === props.locale) ?? all.find((l) => l.default) ?? all[0];
    });
    return (
        <Waiting loaded={languages}>
            <div class="stack" data-ui="languages">
                <LanguageList languages={languages.data()!} reload={languages.reload} set={languages.set} editing={current()?.locale} />
                <Show when={current()}>
                    {(l) => (
                        <For each={[l().locale]}>
                            {() => (
                                <Words
                                    language={l()}
                                    all={languages.data()!.languages}
                                    onPick={(locale) => navigate(`/studio/languages/${locale}`)}
                                    onImported={() => void languages.reload()}
                                />
                            )}
                        </For>
                    )}
                </Show>
            </div>
        </Waiting>
    );
}

/** The site's languages, as a table with the actions each has. */
function LanguageList(props: { languages: Languages; reload: () => Promise<void>; set: (l: Languages) => void; editing?: string }): JSX.Element {
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [renaming, setRenaming] = createSignal<Language | null>(null);
    const [deleting, setDeleting] = createSignal<Language | null>(null);
    const [adding, setAdding] = createSignal(false);
    const [dialogError, setDialogError] = createSignal<unknown>(null);
    const [moving, setMoving] = createSignal<string | null>(null);
    const [order, setOrder] = createSignal<string[] | null>(null);
    const canOrder = () => may(me(), 'orderLanguages');
    const byLocale = createMemo(() => new Map(props.languages.languages.map((l) => [l.locale, l])));
    // The table's order: what the viewer moved, else una-rs's (taken languages first, by position).
    const rows = createMemo(() => {
        const o = order();
        const all = props.languages.languages;
        if (!o) return all.map((l) => l.locale);
        return [...o, ...all.filter((l) => !o.includes(l.locale)).map((l) => l.locale)];
    });
    const taken = () => rows().filter((l) => byLocale().get(l)?.taken);
    const run = async (change: () => Promise<unknown>, done: string) => {
        if (busy()) return false;
        setBusy(true);
        setError(null);
        try {
            await change();
            await props.reload();
            notify({ title: done, kind: 'success' });
            return true;
        } catch (e) {
            setError(e);
            return false;
        } finally {
            setBusy(false);
        }
    };
    const patch = (l: Language, body: Record<string, unknown>) => run(() => send('PATCH', `/admin/i18n/languages/${encodeURIComponent(l.locale)}`, body), t('web.saved'));
    const makeDefault = (l: Language) =>
        run(async () => {
            // The default is `site.default_locale`: the group is saved whole, as Configuration saves it.
            const groups = await get<SettingsGroupInfo[]>('/admin/settings');
            const site = groups.find((g) => g.key === 'site');
            await send('PUT', '/admin/settings/site', { ...((site?.value ?? {}) as Record<string, unknown>), default_locale: l.locale });
        }, t('web.studio.languages.now_default', { language: l.title }));
    /** Moves a language among the taken ones and saves the order at once; focus stays on its handle. */
    const move = async (locale: string, to: number) => {
        const list = taken().filter((l) => l !== locale);
        const at = Math.max(0, Math.min(list.length, to));
        list.splice(at, 0, locale);
        setOrder(list);
        refocus(`lang-${locale}`);
        announce(t('web.studio.move.moved', { position: at + 1, count: list.length, place: t('web.studio.languages.list') }));
        const ok = await run(() => send('PUT', '/admin/i18n/languages/order', { locales: list }), t('web.saved'));
        setOrder(null);
        if (!ok) announce(problemText(error()));
        refocus(`lang-${locale}`);
    };
    const step = (locale: string, d: string) => {
        const i = taken().indexOf(locale);
        if (d === 'up' && i > 0) void move(locale, i - 1);
        if (d === 'down' && i < taken().length - 1) void move(locale, i + 1);
    };
    const add = (form: FormData) => {
        const locale = String(form.get('locale') ?? '').trim();
        const title = String(form.get('title') ?? '').trim();
        setDialogError(null);
        void (async () => {
            setBusy(true);
            try {
                const direction = String(form.get('direction') ?? '');
                await send('POST', '/admin/i18n/languages', { locale, title: title || null, direction: direction === 'ltr' || direction === 'rtl' ? direction : null, enabled: form.get('enabled') === 'on' });
                await props.reload();
                setAdding(false);
                notify({ title: t('web.saved'), kind: 'success' });
            } catch (e) {
                setDialogError(e);
                focusInvalid('language-form');
            } finally {
                setBusy(false);
            }
        })();
    };
    const rename = (form: FormData) => {
        const l = renaming();
        if (!l) return;
        setDialogError(null);
        void (async () => {
            setBusy(true);
            try {
                await send('PATCH', `/admin/i18n/languages/${encodeURIComponent(l.locale)}`, { title: String(form.get('title') ?? '').trim(), direction: String(form.get('direction')) });
                await props.reload();
                setRenaming(null);
                notify({ title: t('web.saved'), kind: 'success' });
            } catch (e) {
                setDialogError(e);
                focusInvalid('language-edit-form');
            } finally {
                setBusy(false);
            }
        })();
    };
    const remove = () => {
        const l = deleting();
        if (!l) return;
        void (async () => {
            setBusy(true);
            setDialogError(null);
            try {
                await send('DELETE', `/admin/i18n/languages/${encodeURIComponent(l.locale)}`);
                await props.reload();
                setDeleting(null);
                notify({ title: t('web.studio.languages.deleted', { language: l.title }), kind: 'success' });
            } catch (e) {
                setDialogError(e);
            } finally {
                setBusy(false);
            }
        })();
    };
    return (
        <section class="card" aria-labelledby="languages-title" data-ui="language-list">
            <div class="toolbar">
                <h2 id="languages-title" class="card-title grow">
                    {t('web.studio.languages.list')}
                </h2>
                <Show when={may(me(), 'addLanguage')}>
                    <button type="button" class="button primary" data-ui="language-add" onClick={() => setAdding(true)}>
                        {t('web.studio.languages.add')}
                    </button>
                </Show>
            </div>
            <Show when={props.languages.configured_default !== props.languages.default}>
                <p class="notice warn" role="note">
                    {t('web.studio.languages.default_unserved', { configured: props.languages.configured_default, language: byLocale().get(props.languages.default)?.title ?? props.languages.default })}
                </p>
            </Show>
            <ProblemNote error={error()} ui="languages-error" />
            <MoveHow />
            <ul class="lang-list" data-ui="language-rows">
                <For each={rows()}>
                    {(locale) => (
                        <Show when={byLocale().get(locale)}>
                            {(l) => (
                                <li
                                    class="lang-row"
                                    data-item
                                    data-ui="language"
                                    data-locale={locale}
                                    data-moving={moving() === locale ? 'true' : undefined}
                                    onDragOver={(e) => {
                                        const from = dragged();
                                        if (!from?.startsWith('lang-') || !l().taken || !canOrder()) return;
                                        e.preventDefault();
                                    }}
                                    onDrop={(e) => {
                                        const from = dragged();
                                        if (!from?.startsWith('lang-') || !l().taken) return;
                                        e.preventDefault();
                                        const src = from.slice(5);
                                        const list = taken().filter((x) => x !== src);
                                        const i = list.indexOf(locale) + (afterHalf(e, e.currentTarget) ? 1 : 0);
                                        void move(src, i);
                                    }}
                                >
                                    <Show when={l().taken && canOrder()} fallback={<span class="move-spacer" aria-hidden="true" />}>
                                        <MoveHandle
                                            id={`lang-${locale}`}
                                            label={t('web.studio.move.named', { name: l().title })}
                                            moving={moving() === locale}
                                            onPick={(on) => setMoving(on ? locale : null)}
                                            onMove={(d) => step(locale, d)}
                                        />
                                    </Show>
                                    <div class="lang-name">
                                        <a href={`/studio/languages/${locale}`} aria-current={props.editing === locale ? 'true' : undefined} data-ui="language-words">
                                            <strong>{l().title}</strong>
                                        </a>{' '}
                                        <code class="muted">{locale}</code>
                                        <span class="chips">
                                            <Show when={l().default}>
                                                <span class="chip" data-ui="language-default">{t('web.studio.languages.default')}</span>
                                            </Show>
                                            <Show when={!l().enabled}>
                                                <span class="chip warn">{l().taken ? t('web.studio.languages.off') : t('web.studio.languages.offered')}</span>
                                            </Show>
                                            <Show when={l().builtin}>
                                                <span class="chip">{t('web.studio.languages.builtin')}</span>
                                            </Show>
                                            <Show when={l().direction === 'rtl'}>
                                                <span class="chip">{t('web.studio.languages.rtl')}</span>
                                            </Show>
                                        </span>
                                    </div>
                                    <div class="lang-progress">
                                        <meter min="0" max={l().total || 1} value={l().translated} aria-label={t('web.studio.languages.worded_of', { language: l().title })} />
                                        <span class="muted">{t('web.studio.languages.worded', { done: l().translated, total: l().total })}</span>
                                        <span class="muted">{t('web.studio.languages.forms', { forms: l().plural_forms.join(', ') })}</span>
                                    </div>
                                    <div class="row-actions lang-actions">
                                        <Show when={may(me(), 'updateLanguage') && !l().default}>
                                            <button type="button" class="button small" data-ui="language-toggle" aria-disabled={busy() ? 'true' : undefined} onClick={() => void patch(l(), { enabled: !l().enabled })}>
                                                {l().enabled ? t('web.studio.languages.switch_off') : t('web.studio.languages.switch_on')}
                                            </button>
                                        </Show>
                                        <Show when={!l().default && may(me(), 'updateSettings')}>
                                            <button type="button" class="button small" data-ui="language-make-default" aria-disabled={busy() ? 'true' : undefined} onClick={() => void makeDefault(l())}>
                                                {t('web.studio.languages.make_default')}
                                            </button>
                                        </Show>
                                        <Show when={may(me(), 'updateLanguage')}>
                                            <button type="button" class="button small" data-ui="language-edit" aria-label={t('web.studio.languages.edit_named', { language: l().title })} onClick={() => setRenaming(l())}>
                                                {t('web.studio.roles.edit')}
                                            </button>
                                        </Show>
                                        <Show when={!l().builtin && !l().default && may(me(), 'deleteLanguage')}>
                                            <button type="button" class="button small" data-ui="language-delete" aria-label={t('web.studio.languages.delete_named', { language: l().title })} onClick={() => setDeleting(l())}>
                                                {t('web.studio.roles.delete')}
                                            </button>
                                        </Show>
                                    </div>
                                </li>
                            )}
                        </Show>
                    )}
                </For>
            </ul>
            <FormDialog open={adding()} title={t('web.studio.languages.add')} submit={t('web.studio.languages.add_submit')} busy={busy()} error={dialogError()} onSubmit={add} onClose={() => (setAdding(false), setDialogError(null))} ui="language-form">
                <TextField name="locale" label={t('web.studio.languages.tag')} help={t('web.studio.languages.tag_help')} required maxlength={35} error={fieldText(dialogError(), 'locale')} />
                <TextField name="title" label={t('web.studio.languages.title')} help={t('web.studio.languages.title_help')} maxlength={60} error={fieldText(dialogError(), 'title')} />
                <label class="ui-field">
                    <span class="ui-label">{t('web.studio.languages.direction')}</span>
                    <select class="ui-input" name="direction" data-ui="language-direction">
                        <option value="">{t('web.studio.languages.direction_own')}</option>
                        <option value="ltr">{t('web.studio.languages.ltr')}</option>
                        <option value="rtl">{t('web.studio.languages.rtl')}</option>
                    </select>
                    <Show when={fieldText(dialogError(), 'direction')}>{(text) => <span class="field-error">{text()}</span>}</Show>
                </label>
                <label class="ui-field inline">
                    <input type="checkbox" role="switch" class="ui-switch" name="enabled" />
                    <span class="ui-label">{t('web.studio.languages.serve_now')}</span>
                    <span class="ui-help">{t('web.studio.languages.serve_now_help')}</span>
                </label>
            </FormDialog>
            <FormDialog
                open={renaming() !== null}
                title={t('web.studio.languages.edit_named', { language: renaming()?.title ?? '' })}
                submit={t('web.save')}
                busy={busy()}
                error={dialogError()}
                onSubmit={rename}
                onClose={() => (setRenaming(null), setDialogError(null))}
                ui="language-edit-form"
            >
                <TextField name="title" label={t('web.studio.languages.title')} value={renaming()?.title} required maxlength={60} error={fieldText(dialogError(), 'title')} />
                <label class="ui-field">
                    <span class="ui-label">{t('web.studio.languages.direction')}</span>
                    <select class="ui-input" name="direction">
                        <option value="ltr" selected={renaming()?.direction !== 'rtl'}>
                            {t('web.studio.languages.ltr')}
                        </option>
                        <option value="rtl" selected={renaming()?.direction === 'rtl'}>
                            {t('web.studio.languages.rtl')}
                        </option>
                    </select>
                </label>
            </FormDialog>
            <FormDialog
                open={deleting() !== null}
                title={t('web.studio.languages.delete_named', { language: deleting()?.title ?? '' })}
                description={t('web.studio.languages.delete_sure')}
                submit={t('web.studio.roles.delete')}
                danger
                busy={busy()}
                error={dialogError()}
                onSubmit={remove}
                onClose={() => (setDeleting(null), setDialogError(null))}
                ui="language-delete-form"
            >
                <></>
            </FormDialog>
        </section>
    );
}

/** One language's words: filters, the keys page by page, a custom key, and the file out and in. */
function Words(props: { language: Language; all: Language[]; onPick: (locale: string) => void; onImported: () => void }): JSX.Element {
    const locale = () => props.language.locale;
    const modules = load(() => get<ModuleKeys[]>('/admin/i18n/modules'));
    const [q, setQ] = createSignal('');
    const [module, setModule] = createSignal('');
    const [state, setState] = createSignal<KeyState>('all');
    const [keys, setKeys] = createSignal<string[]>([]);
    const [rows, setRows] = createSignal<Record<string, Key>>({});
    const [cursor, setCursor] = createSignal<string | null>(null);
    const [loading, setLoading] = createSignal(true);
    const [error, setError] = createSignal<unknown>(null);
    const [drafts, setDrafts] = createSignal<Record<string, string>>({});
    const [adding, setAdding] = createSignal(false);
    const [addError, setAddError] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal(false);
    const [imported, setImported] = createSignal<{ result?: Schemas['ImportedMessages']; refused?: { key: string; words: string }[]; error?: unknown } | null>(null);
    // Showing only the keys with typed words, wherever the search has taken the list.
    const [onlyDrafts, setOnlyDrafts] = createSignal(false);
    let picker: HTMLSelectElement | undefined;
    useUnsaved(() => Object.keys(drafts()).length > 0);
    keepOnStay(() => picker, locale);
    let seq = 0;
    const fetchPage = async (after: string | null) => {
        const mine = ++seq;
        setLoading(true);
        const params = new URLSearchParams({ limit: String(PAGE) });
        params.set('locale', locale());
        if (q().trim()) params.set('q', q().trim());
        if (module()) params.set('module', module());
        if (state() !== 'all') params.set('state', state());
        if (after) params.set('cursor', after);
        try {
            const page = await get<Page<Key>>(`/admin/i18n/keys?${params}`);
            if (mine !== seq) return;
            const more = Object.fromEntries(page.items.map((k) => [k.key, k]));
            // A key with typed words keeps its row when the list moves on, so its words can be found and saved.
            const typed = Object.fromEntries(Object.keys(drafts()).flatMap((k) => (rows()[k] ? [[k, rows()[k]]] : [])));
            setRows(after ? { ...rows(), ...more } : { ...typed, ...more });
            setKeys(after ? [...keys(), ...page.items.map((k) => k.key).filter((k) => !keys().includes(k))] : page.items.map((k) => k.key));
            setCursor(page.next_cursor);
            setError(null);
        } catch (e) {
            if (mine === seq) setError(e);
        } finally {
            if (mine === seq) setLoading(false);
        }
    };
    // A new search waits for typing to pause; the other filters ask at once.
    let timer: ReturnType<typeof setTimeout> | undefined;
    createEffect(
        () => [q(), module(), state()] as const,
        (_, before) => {
            clearTimeout(timer);
            setOnlyDrafts(false);
            if (before === undefined) return void fetchPage(null);
            timer = setTimeout(() => void fetchPage(null), 300);
        },
    );
    onCleanup(() => clearTimeout(timer));
    const editable = () => may(me(), 'setMessageOverride');
    const saveKey = async (key: string, message: string) => {
        const row = rows()[key];
        if (!row) return;
        const saved = await send<Schemas['MessageOverride'] | undefined>('PUT', `/admin/i18n/${encodeURIComponent(locale())}/${encodeURIComponent(key)}`, { message });
        setRows({ ...rows(), [key]: { ...row, message: saved ? saved.message : null, source: saved ? saved.source : null, stale: false } });
        // Typed over again while the save was on its way: that is not what una-rs stored, and stays a draft.
        const now = drafts()[key];
        if (now !== message && now !== (saved?.message ?? '')) return;
        const { [key]: _, ...rest } = drafts();
        setDrafts(rest);
    };
    const resetKey = async (key: string) => {
        const row = rows()[key];
        if (!row) return;
        // `.` and `..` can't travel in a path: those go by the query.
        const path = key === '.' || key === '..' ? `/admin/i18n/${encodeURIComponent(row.locale)}?key=${encodeURIComponent(key)}` : `/admin/i18n/${encodeURIComponent(row.locale)}/${encodeURIComponent(key)}`;
        const before = drafts()[key];
        await send('DELETE', path);
        const gone = row.orphaned || (row.module === 'custom' && !row.builtin);
        // Typed over again while the reset was on its way: kept as a draft, unless the key itself is gone.
        if (gone || drafts()[key] === before) {
            const { [key]: _, ...rest } = drafts();
            setDrafts(rest);
        }
        if (gone) {
            setKeys(keys().filter((k) => k !== key));
        } else setRows({ ...rows(), [key]: { ...row, message: null, source: null, stale: false } });
    };
    const addCustom = (form: FormData) => {
        const name = String(form.get('key') ?? '').trim().replace(/^custom\./, '');
        const message = String(form.get('message') ?? '');
        setAddError(null);
        void (async () => {
            setBusy(true);
            try {
                await send('PUT', `/admin/i18n/${encodeURIComponent(locale())}/${encodeURIComponent(`custom.${name}`)}`, { message });
                setAdding(false);
                notify({ title: t('web.saved'), kind: 'success' });
                setModule('custom');
                void fetchPage(null);
            } catch (e) {
                setAddError(e);
                focusInvalid('custom-key-form');
            } finally {
                setBusy(false);
            }
        })();
    };
    const exportFile = async (missing: boolean) => {
        try {
            const data = await get<Record<string, string>>(`/admin/i18n/languages/${encodeURIComponent(locale())}/export${missing ? '?missing=true' : ''}`);
            download(`${locale()}${missing ? '.missing' : ''}.json`, data);
        } catch (e) {
            notify({ title: problemText(e), kind: 'error' });
        }
    };
    const importFile = async (file: File) => {
        setImported(null);
        // Refused before it is read: a file una-rs would refuse anyway is not read into the tab and sent whole.
        if (file.size > MOST_BYTES) return void setImported({ error: new Problem(413, 'payload_too_large') });
        let entries: Record<string, string>;
        try {
            const parsed: unknown = JSON.parse(await file.text());
            if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed) || !Object.values(parsed).every((v) => typeof v === 'string')) throw new Error('shape');
            entries = parsed as Record<string, string>;
        } catch {
            setImported({ error: new Problem(0, 'bad_file') });
            return;
        }
        if (Object.keys(entries).length > MOST_ENTRIES) return void setImported({ error: new Problem(422, 'too_many_entries') });
        setBusy(true);
        try {
            const result = await send<Schemas['ImportedMessages']>('PUT', `/admin/i18n/languages/${encodeURIComponent(locale())}/import`, entries);
            setImported({ result });
            props.onImported();
            void fetchPage(null);
        } catch (e) {
            const refused = e instanceof Problem ? e.errors.map((x) => ({ key: x.field, words: has(`problem.${x.code}`) ? t(`problem.${x.code}`) : t('web.problem.field', { code: x.code }) })) : [];
            setImported({ error: e, refused });
        } finally {
            setBusy(false);
        }
    };
    const typedKeys = () => Object.keys(drafts()).filter((k) => rows()[k]);
    const listed = () => keys().filter((k) => rows()[k]);
    // Typed words the list doesn't show (the search moved on): said, with a way back to them.
    const hiddenDrafts = () => typedKeys().filter((k) => !keys().includes(k));
    const draftsView = () => onlyDrafts() && typedKeys().length > 0;
    const shown = () => (draftsView() ? typedKeys() : listed());
    return (
        <section class="card" aria-labelledby="words-title" data-ui="words" data-locale={locale()}>
            <div class="toolbar">
                <h2 id="words-title" class="card-title grow" tabindex="-1">
                    {t('web.studio.languages.words_in', { language: props.language.title })}
                </h2>
                <label class="ui-field">
                    <span class="ui-label">{t('web.studio.languages.language')}</span>
                    <select class="ui-input" data-ui="words-language" ref={(el: HTMLSelectElement) => (picker = el)} onChange={(e) => props.onPick(e.currentTarget.value)}>
                        <For each={props.all}>{(l) => <option value={l.locale} selected={l.locale === locale()}>{l.title}</option>}</For>
                    </select>
                </label>
            </div>
            <div class="filters words-filters">
                <label class="ui-field grow">
                    <span class="ui-label">{t('web.studio.languages.search')}</span>
                    <input class="ui-input" type="search" data-ui="words-search" maxlength={200} value={q()} onInput={(e) => setQ(e.currentTarget.value)} placeholder={t('web.studio.languages.search_hint')} />
                </label>
                <label class="ui-field">
                    <span class="ui-label">{t('web.studio.languages.module')}</span>
                    <select class="ui-input" data-ui="words-module" onChange={(e) => setModule(e.currentTarget.value)}>
                        <option value="">{t('web.studio.languages.every_module')}</option>
                        <For each={modules.data() ?? []}>
                            {(m) => (
                                <option value={m.module} selected={m.module === module()}>
                                    {`${moduleWords(m.module)} (${m.keys})`}
                                </option>
                            )}
                        </For>
                    </select>
                </label>
                <label class="ui-field">
                    <span class="ui-label">{t('web.studio.languages.show')}</span>
                    <select class="ui-input" data-ui="words-state" onChange={(e) => setState(e.currentTarget.value as KeyState)}>
                        <For each={['all', 'missing', 'overridden', 'orphaned'] as KeyState[]}>{(s) => <option value={s} selected={s === state()}>{t(`web.studio.languages.state.${s}`)}</option>}</For>
                    </select>
                </label>
            </div>
            <div class="actions start words-file">
                <button type="button" class="button small" data-ui="words-export" onClick={() => void exportFile(false)}>
                    {t('web.studio.languages.export')}
                </button>
                <button type="button" class="button small" data-ui="words-export-missing" onClick={() => void exportFile(true)}>
                    {t('web.studio.languages.export_missing')}
                </button>
                <Show when={may(me(), 'importMessages')}>
                    <label class="button small file-button">
                        {t('web.studio.languages.import')}
                        <input
                            type="file"
                            accept=".json,application/json"
                            class="visually-hidden"
                            data-ui="words-import"
                            onChange={(e) => {
                                const file = e.currentTarget.files?.[0];
                                e.currentTarget.value = '';
                                if (file) void importFile(file);
                            }}
                        />
                    </label>
                </Show>
                <Show when={editable()}>
                    <button type="button" class="button small" data-ui="custom-key-add" onClick={() => setAdding(true)}>
                        {t('web.studio.languages.add_custom')}
                    </button>
                </Show>
            </div>
            <Show when={imported()}>
                {(i) => (
                    <div class="notice" role="status" data-ui="import-result">
                        <Show when={i().result}>{(r) => <p>{t('web.studio.languages.imported', { set: r().set, removed: r().removed, unchanged: r().unchanged })}</p>}</Show>
                        <Show when={i().error}>
                            <p class="form-error">{(i().error as Problem).code === 'bad_file' ? t('web.studio.languages.bad_file') : problemText(i().error)}</p>
                        </Show>
                        <Show when={(i().refused ?? []).length > 0}>
                            <p>{t('web.studio.languages.refused', { count: i().refused!.length })}</p>
                            <ul class="refused" data-ui="import-refused">
                                <For each={i().refused!.slice(0, 50)}>
                                    {(r) => (
                                        <li>
                                            <code>{r.key}</code> {r.words}
                                        </li>
                                    )}
                                </For>
                            </ul>
                        </Show>
                    </div>
                )}
            </Show>
            <ProblemNote error={error()} ui="words-error" />
            <Show
                when={draftsView()}
                fallback={
                    <Show when={hiddenDrafts().length > 0}>
                        <p class="notice" data-ui="words-hidden-drafts">
                            {t('web.studio.languages.unsaved_hidden', { count: hiddenDrafts().length })}{' '}
                            <button type="button" class="link-button" data-ui="words-show-drafts" onClick={() => setOnlyDrafts(true)}>
                                {t('web.studio.languages.show_unsaved')}
                            </button>
                        </p>
                    </Show>
                }
            >
                <p class="notice" data-ui="words-drafts">
                    {t('web.studio.languages.unsaved_only', { count: typedKeys().length })}{' '}
                    <button type="button" class="link-button" data-ui="words-back-to-list" onClick={() => setOnlyDrafts(false)}>
                        {t('web.studio.languages.back_to_list')}
                    </button>
                </p>
            </Show>
            <p class="muted" role="status" data-ui="words-count">
                {loading() ? t('web.pending') : t('web.studio.languages.listed', { count: shown().length })}
            </p>
            <ul class="word-list" data-ui="word-rows">
                <For each={shown()}>
                    {(key) => (
                        <Word
                            row={() => rows()[key]}
                            language={props.language}
                            editable={editable()}
                            draft={drafts()[key]}
                            onDraft={(text) => {
                                const row = rows()[key];
                                const stored = row?.message ?? '';
                                const next = { ...drafts() };
                                if (text === stored) delete next[key];
                                else next[key] = text;
                                setDrafts(next);
                            }}
                            onSave={(text) => saveKey(key, text)}
                            onReset={() => resetKey(key)}
                        />
                    )}
                </For>
            </ul>
            <Show when={cursor() && !draftsView()}>
                <button type="button" class="button" data-ui="words-more" aria-disabled={loading() ? 'true' : undefined} onClick={() => !loading() && void fetchPage(cursor())}>
                    {t('web.studio.languages.more')}
                </button>
            </Show>
            <FormDialog
                open={adding()}
                title={t('web.studio.languages.add_custom')}
                description={t('web.studio.languages.custom_help', { language: props.language.title })}
                submit={t('web.save')}
                busy={busy()}
                error={addError()}
                onSubmit={addCustom}
                onClose={() => (setAdding(false), setAddError(null))}
                ui="custom-key-form"
            >
                <TextField name="key" label={t('web.studio.languages.custom_key')} help={t('web.studio.languages.custom_key_help')} required maxlength={120} error={fieldText(addError(), 'key')} />
                <TextField name="message" label={t('web.studio.languages.message')} required maxlength={10000} error={fieldText(addError(), 'message')} />
            </FormDialog>
        </section>
    );
}

/** A key: what the server ships beside what this site says, and the site's words to change. */
function Word(props: {
    row: () => Key | undefined;
    language: Language;
    editable: boolean;
    draft: string | undefined;
    onDraft: (text: string) => void;
    onSave: (text: string) => Promise<void>;
    onReset: () => Promise<void>;
}): JSX.Element {
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    let box: HTMLTextAreaElement | undefined;
    const row = () => props.row()!;
    const id = () => `w-${row().key}`.replace(/[^a-z0-9_-]+/gi, '-');
    const shipped = () => row().builtin ?? row().english ?? '';
    const isPlural = () => findPlural(row().english ?? row().builtin ?? '') !== null;
    const missing = () => missingForms(props.draft ?? row().message ?? '', props.language.plural_forms);
    // The box shows what is stored whenever nothing is typed over it: words an import or a reload changed reach it,
    // so an edit starts from what the site says now. Typed words stay until they are saved or dropped.
    createEffect(
        () => [row().message ?? '', props.draft] as const,
        ([stored, draft]) => {
            if (box && draft === undefined && box.value !== stored) box.value = stored;
        },
    );
    /** The message with this language's plural forms: from what is typed, else what is built in for it, else English. */
    const withForms = () => {
        const forms = props.language.plural_forms;
        for (const base of [box?.value ?? '', row().builtin ?? '', row().english ?? '']) {
            const written = pluralTemplate(base, forms);
            if (written !== null) return written;
        }
        return null;
    };
    const errorText = () => fieldText(error(), 'message') ?? fieldText(error(), 'key') ?? (error() ? problemText(error()) : null);
    const act = async (run: () => Promise<void>, done: string) => {
        if (busy()) return;
        setBusy(true);
        setError(null);
        try {
            await run();
            notify({ title: done, kind: 'success' });
        } catch (e) {
            setError(e);
            box?.focus();
        } finally {
            setBusy(false);
        }
    };
    const editableHere = () => props.editable && row().editable;
    return (
        <li class="word" data-ui="word" data-key={row().key} data-overridden={row().message != null ? 'true' : undefined}>
            <div class="word-head">
                <code class="word-key">{row().key}</code>
                <span class="chips">
                    <Show when={row().module}>{(m) => <span class="chip">{moduleWords(m())}</span>}</Show>
                    <Show when={row().message != null}>
                        <span class="chip" data-ui="word-changed">{t('web.studio.languages.changed')}</span>
                    </Show>
                    <Show when={row().stale}>
                        <span class="chip warn">{t('web.studio.languages.stale')}</span>
                    </Show>
                    <Show when={row().orphaned}>
                        <span class="chip warn">{t('web.studio.languages.orphaned', { locale: row().locale })}</span>
                    </Show>
                </span>
            </div>
            <div class="word-sides">
                <div class="word-side">
                    <span class="ui-label">{row().builtin != null ? t('web.studio.languages.shipped') : t('web.studio.languages.english')}</span>
                    <p class="word-text" data-ui="word-shipped">{shipped() || <span class="muted">{t('web.studio.languages.nothing')}</span>}</p>
                    <Show when={row().builtin != null && row().english != null && row().english !== row().builtin && props.language.locale !== 'en'}>
                        <span class="ui-help">
                            {t('web.studio.languages.in_english')} {row().english}
                        </span>
                    </Show>
                    <Show when={row().arguments.length > 0}>
                        <span class="ui-help">{t('web.studio.languages.arguments', { names: row().arguments.map((a) => `{${a}}`).join(' ') })}</span>
                    </Show>
                </div>
                <div class="word-side ui-field">
                    <label class="ui-label" for={id()}>
                        {t('web.studio.languages.this_site')}
                    </label>
                    <textarea
                        ref={(el: HTMLTextAreaElement) => {
                            box = el;
                            el.value = props.draft ?? row().message ?? '';
                        }}
                        id={id()}
                        class="ui-input word-box"
                        rows={Math.min(6, Math.max(2, Math.ceil(shipped().length / 60)))}
                        readonly={!editableHere()}
                        placeholder={editableHere() ? t('web.studio.languages.as_shipped') : ''}
                        data-ui="word-box"
                        aria-invalid={errorText() ? 'true' : undefined}
                        aria-describedby={[isPlural() ? `${id()}-forms` : '', errorText() ? `${id()}-error` : ''].filter(Boolean).join(' ') || undefined}
                        onInput={(e) => props.onDraft(e.currentTarget.value)}
                    />
                    <Show when={isPlural()}>
                        <span class="ui-help" id={`${id()}-forms`}>
                            {t('web.studio.languages.plural_forms', { language: props.language.title, forms: props.language.plural_forms.join(', ') })}
                            <Show when={missing().length > 0}> {t('web.studio.languages.plural_missing', { forms: missing().join(', ') })}</Show>
                        </span>
                    </Show>
                    <Show when={errorText()}>
                        <span class="field-error" id={`${id()}-error`} data-ui="field-error">
                            {errorText()}
                        </span>
                    </Show>
                    <Show when={editableHere() || row().orphaned}>
                        <div class="actions start">
                            <Show when={editableHere()}>
                                <button
                                    type="button"
                                    class="button small primary"
                                    data-ui="word-save"
                                    aria-disabled={busy() || props.draft === undefined ? 'true' : undefined}
                                    onClick={() => {
                                        if (props.draft === undefined || !box) return;
                                        const text = box.value;
                                        if (text.trim() === '') return void act(() => props.onReset(), t('web.studio.languages.put_back'));
                                        void act(() => props.onSave(text), t('web.saved'));
                                    }}
                                >
                                    {t('web.save')}
                                </button>
                                <Show when={isPlural() && props.language.plural_forms.length > 0}>
                                    <button
                                        type="button"
                                        class="button small"
                                        data-ui="word-plural"
                                        onClick={() => {
                                            const written = withForms();
                                            if (!box || written === null) return;
                                            box.value = written;
                                            props.onDraft(box.value);
                                            box.focus();
                                        }}
                                    >
                                        {t('web.studio.languages.write_plural')}
                                    </button>
                                </Show>
                            </Show>
                            <Show when={row().message != null || props.draft !== undefined}>
                                <button
                                    type="button"
                                    class="button small"
                                    data-ui="word-reset"
                                    aria-disabled={busy() ? 'true' : undefined}
                                    onClick={() => {
                                        if (row().message == null && box) {
                                            // Only a draft: drop it.
                                            box.value = '';
                                            props.onDraft('');
                                            return;
                                        }
                                        void act(async () => {
                                            await props.onReset();
                                            // Words typed while it was on its way stay in the box, as a draft.
                                            if (box && props.draft === undefined) box.value = '';
                                        }, row().orphaned ? t('web.studio.languages.removed') : t('web.studio.languages.put_back'));
                                    }}
                                >
                                    {row().orphaned ? t('web.studio.roles.delete') : t('web.studio.languages.reset')}
                                </button>
                            </Show>
                        </div>
                    </Show>
                </div>
            </div>
        </li>
    );
}
