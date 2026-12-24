/**
 * Studio > Audit log (`listAudit`): every change made in Studio, on the
 * command line or by an import, moderation decisions, staff changes to
 * others' items, and each read of private data with its reason, newest
 * first, a page at a time by its cursor. The server filters: by kind of
 * change (an action's family, `role`, `moderation`, `elevation`…), by who
 * acted, by whom an entry is about (an account, for a data access request,
 * or an item) and by dates; the cursor keeps the filters. The filters are
 * in the address, so "everything about this account" is a link to share.
 * A row opens to its details; an entry about an account or an item narrows
 * the log to it. Who made a change is its account, "you" for the viewer,
 * or the command line.
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { catalog, has, t } from '../app/i18n';
import { me } from '../app/session';
import { DATE_WORDS } from '../app/control-words';
import { ChoiceControl, DateControl } from '../ui/form-controls';
import { ProblemNote, when } from './load';
import { Busy } from '../ui/wait';

type Entry = Schemas['AuditEntry'] & {
    profile_id?: string | null;
    subject_account_id?: string | null;
    subject_profile_id?: string | null;
    subject_item_id?: string | null;
    elevation_id?: string | null;
};
type Page = { items: Entry[]; next_cursor?: string | null };

/** The families the server knows; any other is shown by its name. */
const FAMILIES = ['role', 'studio_role', 'permission', 'settings', 'module', 'moderation', 'report', 'elevation', 'account', 'audit', 'jobs', 'i18n', 'layout', 'fields', 'media', 'payments', 'agents', 'notify', 'invites', 'posts', 'discussions'];

type Filters = { action: string; actor: string; about: 'account' | 'item'; subject: string; since: string; until: string };

const ID = /^\d{1,19}$/;

function readFilters(): Filters {
    const q = new URLSearchParams(location.search);
    const item = q.get('subject_item') ?? '';
    return {
        action: q.get('action') ?? '',
        actor: q.get('actor') ?? '',
        about: item ? 'item' : 'account',
        subject: item || (q.get('subject_account') ?? ''),
        since: q.get('since')?.slice(0, 10) ?? '',
        until: q.get('until')?.slice(0, 10) ?? '',
    };
}

/** A day typed in a date field, as the instant it starts where the viewer is. */
const dayStart = (day: string, plus = 0) => {
    const d = new Date(`${day}T00:00`);
    d.setDate(d.getDate() + plus);
    return d.toISOString();
};

function query(f: Filters): URLSearchParams {
    const p = new URLSearchParams();
    if (f.action) p.set('action', f.action);
    if (ID.test(f.actor.trim())) p.set('actor', f.actor.trim());
    if (ID.test(f.subject.trim())) p.set(f.about === 'item' ? 'subject_item' : 'subject_account', f.subject.trim());
    if (f.since) p.set('since', dayStart(f.since));
    // The end day is the last one shown.
    if (f.until) p.set('until', dayStart(f.until, 1));
    return p;
}

export function Audit(): JSX.Element {
    const [items, setItems] = createSignal<Entry[]>([]);
    const [next, setNext] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [loaded, setLoaded] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [filters, setFilters] = createSignal<Filters>(readFilters());
    const [open, setOpen] = createSignal<string | null>(null);
    const locale = () => catalog()?.locale ?? 'en';
    let asked = 0;
    // The filters asked for are passed in: a signal set a moment ago may
    // still read as before until Solid applies it.
    const fetchPage = async (f: Filters, more: boolean) => {
        const ask = ++asked;
        setBusy(true);
        setError(null);
        try {
            const p = query(f);
            p.set('limit', '50');
            if (more && next()) p.set('cursor', next()!);
            const page = await get<Page>(`/admin/audit?${p}`);
            // A later change of the filters wins over an answer still on its way.
            if (ask !== asked) return;
            setItems(more ? [...items(), ...page.items] : page.items);
            setNext(page.next_cursor ?? null);
            setLoaded(true);
        } catch (e) {
            if (ask === asked) setError(e);
        } finally {
            if (ask === asked) setBusy(false);
        }
    };
    const change = (patch: Partial<Filters>) => {
        const f = { ...filters(), ...patch };
        setFilters(f);
        const p = query(f);
        const search = p.toString();
        history.replaceState(history.state, '', `${location.pathname}${search ? `?${search}` : ''}`);
        setOpen(null);
        void fetchPage(f, false);
    };
    queueMicrotask(() => void fetchPage(filters(), false));
    const narrowed = () => {
        const f = filters();
        return !!(f.action || f.actor.trim() || f.subject.trim() || f.since || f.until);
    };
    const who = (e: Entry) => {
        if (e.account_id && e.account_id === me()?.account.id) return t('web.studio.audit.you');
        if (e.account_id) return e.account_id;
        const by = (e.details as { by?: string } | null)?.by;
        return by === 'cli' ? t('web.studio.audit.cli') : by === 'import' ? t('web.studio.audit.import') : t('web.studio.audit.system');
    };
    const reason = (e: Entry) => (e.details as { reason?: unknown } | null)?.reason;
    const kindWords = (k: string) => (has(`web.studio.audit.kind.${k}`) ? t(`web.studio.audit.kind.${k}`) : k);
    const field = (label: string, input: JSX.Element, grow = false) => (
        <label class={grow ? 'ui-field grow' : 'ui-field'}>
            <span class="ui-label">{label}</span>
            {input}
        </label>
    );
    return (
        <>
            <section class="card">
                <div class="filters" role="search" data-ui="audit-filter">
                    <ChoiceControl
                        id="audit-kind"
                        ui="audit-kind"
                        label={t('web.studio.audit.kind')}
                        none={t('web.studio.audit.every_kind')}
                        size="small"
                        choices={FAMILIES.map((k) => ({ value: k, label: kindWords(k) }))}
                        value={filters().action}
                        onChange={(action) => change({ action })}
                    />
                    {field(t('web.studio.audit.actor'), <input class="ui-input small" inputmode="numeric" placeholder={t('web.studio.audit.id_placeholder')} value={filters().actor} onChange={(e) => change({ actor: e.currentTarget.value })} data-ui="audit-actor" />)}
                    <ChoiceControl
                        id="audit-about"
                        ui="audit-about"
                        label={t('web.studio.audit.subject')}
                        required
                        size="small"
                        choices={[
                            { value: 'account', label: t('web.studio.audit.subject_kind.account') },
                            { value: 'item', label: t('web.studio.audit.subject_kind.item') },
                        ]}
                        value={filters().about}
                        onChange={(about) => change({ about: about as Filters['about'] })}
                    />
                    {field(t('web.studio.audit.subject_id'), <input class="ui-input small" inputmode="numeric" placeholder={t('web.studio.audit.id_placeholder')} value={filters().subject} onChange={(e) => change({ subject: e.currentTarget.value })} data-ui="audit-subject" />, true)}
                    <DateControl id="audit-since" ui="audit-since" label={t('web.studio.audit.since')} size="small" locale={locale()} max={filters().until || undefined} value={filters().since} onChange={(since) => since !== filters().since && change({ since })} words={DATE_WORDS()} />
                    <DateControl id="audit-until" ui="audit-until" label={t('web.studio.audit.until')} size="small" locale={locale()} min={filters().since || undefined} value={filters().until} onChange={(until) => until !== filters().until && change({ until })} words={DATE_WORDS()} />
                </div>
                <p class="muted" role="status" data-ui="audit-count">
                    {t('web.studio.audit.loaded', { count: items().length })}
                    <Show when={narrowed()}>
                        {' '}
                        <button type="button" class="button link" data-ui="audit-reset" onClick={() => change({ action: '', actor: '', subject: '', since: '', until: '' })}>
                            {t('web.studio.audit.reset')}
                        </button>
                    </Show>
                </p>
            </section>
            <ProblemNote error={error()} />
            <Show when={loaded()} fallback={<div class="card" aria-busy="true"><Busy>{t('web.pending')}</Busy></div>}>
                <Show when={items().length > 0} fallback={<p class="card muted" data-ui="audit-empty">{t('web.studio.audit.empty')}</p>}>
                    <div class="manage-wrap card flush" aria-busy={busy() ? 'true' : undefined}>
                        <div class="table-scroll">
                            <table class="table manage-table" data-ui="audit">
                                <thead>
                                    <tr>
                                        <th scope="col">{t('web.studio.audit.when')}</th>
                                        <th scope="col">{t('web.studio.audit.action')}</th>
                                        <th scope="col">{t('web.studio.audit.target')}</th>
                                        <th scope="col">{t('web.studio.audit.who')}</th>
                                        <th scope="col">{t('web.studio.audit.subject')}</th>
                                    </tr>
                                </thead>
                                <For each={items()}>
                                    {(e) => (
                                        <tbody>
                                            <tr data-ui="audit-row" data-action={e.action}>
                                                <td class="nowrap muted" data-label={t('web.studio.audit.when')}>{when(e.created_at, locale())}</td>
                                                <td data-label={t('web.studio.audit.action')}>
                                                    <button type="button" class="button link" aria-expanded={open() === e.id ? 'true' : 'false'} aria-controls={`audit-${e.id}`} onClick={() => setOpen(open() === e.id ? null : e.id)}>
                                                        <code>{e.action}</code>
                                                    </button>
                                                    <Show when={typeof reason(e) === 'string'}>
                                                        <div class="muted" data-ui="audit-reason">
                                                            {t('web.studio.audit.reason')}: {String(reason(e))}
                                                        </div>
                                                    </Show>
                                                </td>
                                                <td data-label={t('web.studio.audit.target')}>
                                                    <code class="wrap">{e.target}</code>
                                                </td>
                                                <td class="muted" data-label={t('web.studio.audit.who')}>{who(e)}</td>
                                                <td data-label={t('web.studio.audit.subject')}>
                                                    <Show when={e.subject_account_id}>
                                                        <button type="button" class="button link" data-ui="audit-about-account" onClick={() => change({ about: 'account', subject: e.subject_account_id ?? '' })}>
                                                            {t('web.studio.audit.subject_kind.account')} {e.subject_account_id}
                                                        </button>
                                                    </Show>
                                                    <Show when={e.subject_item_id}>
                                                        <button type="button" class="button link" data-ui="audit-about-item" onClick={() => change({ about: 'item', subject: e.subject_item_id ?? '' })}>
                                                            {t('web.studio.audit.subject_kind.item')} {e.subject_item_id}
                                                        </button>
                                                    </Show>
                                                </td>
                                            </tr>
                                        <tr id={`audit-${e.id}`} hidden={open() !== e.id} class="audit-detail">
                                            <td colspan={5}>
                                                <dl class="details">
                                                    <For each={Object.entries((e.details ?? {}) as Record<string, unknown>)}>
                                                        {([k, v]) => (
                                                            <div>
                                                                <dt>{k}</dt>
                                                                <dd>
                                                                    <code class="wrap">{typeof v === 'string' ? v : JSON.stringify(v)}</code>
                                                                </dd>
                                                            </div>
                                                        )}
                                                    </For>
                                                    <Show when={e.ip}>
                                                        <div>
                                                            <dt>{t('web.studio.audit.ip')}</dt>
                                                            <dd>
                                                                <code>{e.ip}</code>
                                                            </dd>
                                                        </div>
                                                    </Show>
                                                </dl>
                                            </td>
                                        </tr>
                                    </tbody>
                                )}
                            </For>
                        </table>
                        </div>
                    </div>
                </Show>
            </Show>
            <Show when={next()}>
                <div>
                    <button type="button" class="button" aria-disabled={busy() ? 'true' : undefined} data-ui="audit-more" onClick={() => !busy() && void fetchPage(filters(), true)}>
                        {t('web.studio.audit.more')}
                    </button>
                </div>
            </Show>
        </>
    );
}
