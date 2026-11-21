/**
 * Studio > Audit log (`listAudit`): every admin change, newest first, a
 * page at a time by its cursor. The route takes no filters, so the screen
 * narrows the rows it has loaded, by the kind of change (the action's
 * first part: `role`, `studio_role`, `settings`…) and by text in the
 * target or the details, and says so; a row opens to its details. Who made
 * a change is its account, "you" for the viewer, or the command line.
 */
import { createMemo, createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { catalog, has, t } from '../app/i18n';
import { me } from '../app/session';
import { ProblemNote, when } from './load';

type Entry = Schemas['AuditEntry'];
type Page = Schemas['Page_AuditEntry'];

const family = (action: string) => action.split('.')[0];

export function Audit(): JSX.Element {
    const [items, setItems] = createSignal<Entry[]>([]);
    const [next, setNext] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [loaded, setLoaded] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [kind, setKind] = createSignal('');
    const [text, setText] = createSignal('');
    const [open, setOpen] = createSignal<string | null>(null);
    const locale = () => catalog()?.locale ?? 'en';
    const fetchPage = async (more: boolean) => {
        setBusy(true);
        setError(null);
        try {
            const p = new URLSearchParams({ limit: '50' });
            if (more && next()) p.set('cursor', next()!);
            const page = await get<Page>(`/admin/audit?${p}`);
            setItems(more ? [...items(), ...page.items] : page.items);
            setNext(page.next_cursor ?? null);
            setLoaded(true);
        } catch (e) {
            setError(e);
        } finally {
            setBusy(false);
        }
    };
    void fetchPage(false);
    const kinds = createMemo(() => [...new Set(items().map((e) => family(e.action)))].sort());
    const shown = createMemo(() => {
        const q = text().trim().toLowerCase();
        return items().filter((e) => (!kind() || family(e.action) === kind()) && (!q || e.target.toLowerCase().includes(q) || e.action.includes(q) || JSON.stringify(e.details).toLowerCase().includes(q)));
    });
    const who = (e: Entry) => {
        if (e.account_id && e.account_id === me()?.account.id) return t('web.studio.audit.you');
        if (e.account_id) return e.account_id;
        const by = (e.details as { by?: string } | null)?.by;
        return by === 'cli' ? t('web.studio.audit.cli') : by === 'import' ? t('web.studio.audit.import') : t('web.studio.audit.system');
    };
    const kindWords = (k: string) => (has(`web.studio.audit.kind.${k}`) ? t(`web.studio.audit.kind.${k}`) : k);
    return (
        <>
            <section class="card">
                <div class="filters" role="search" data-ui="audit-filter">
                    <label class="ui-field">
                        <span class="ui-label">{t('web.studio.audit.kind')}</span>
                        <select class="ui-input" value={kind()} onChange={(e) => setKind(e.currentTarget.value)} data-ui="audit-kind">
                            <option value="">{t('web.studio.audit.every_kind')}</option>
                            <For each={kinds()}>{(k) => <option value={k}>{kindWords(k)}</option>}</For>
                        </select>
                    </label>
                    <label class="ui-field grow">
                        <span class="ui-label">{t('web.studio.audit.text')}</span>
                        <input class="ui-input" type="search" value={text()} onInput={(e) => setText(e.currentTarget.value)} data-ui="audit-text" />
                    </label>
                </div>
                <p class="muted" role="status" data-ui="audit-count">
                    {kind() || text().trim() ? t('web.studio.audit.filtered', { shown: shown().length, count: items().length }) : t('web.studio.audit.loaded', { count: items().length })}
                </p>
            </section>
            <ProblemNote error={error()} />
            <Show when={loaded()} fallback={<div class="card" aria-busy="true">{t('web.pending')}</div>}>
                <Show when={shown().length > 0} fallback={<p class="card muted" data-ui="audit-empty">{t('web.studio.audit.empty')}</p>}>
                    <div class="table-scroll card flush">
                        <table class="table" data-ui="audit">
                            <thead>
                                <tr>
                                    <th scope="col">{t('web.studio.audit.when')}</th>
                                    <th scope="col">{t('web.studio.audit.action')}</th>
                                    <th scope="col">{t('web.studio.audit.target')}</th>
                                    <th scope="col">{t('web.studio.audit.who')}</th>
                                </tr>
                            </thead>
                            <For each={shown()}>
                                {(e) => (
                                    <tbody>
                                        <tr data-ui="audit-row" data-action={e.action}>
                                            <td class="nowrap muted">{when(e.created_at, locale())}</td>
                                            <td>
                                                <button type="button" class="link-button" aria-expanded={open() === e.id ? 'true' : 'false'} aria-controls={`audit-${e.id}`} onClick={() => setOpen(open() === e.id ? null : e.id)}>
                                                    <code>{e.action}</code>
                                                </button>
                                            </td>
                                            <td>
                                                <code class="wrap">{e.target}</code>
                                            </td>
                                            <td class="muted">{who(e)}</td>
                                        </tr>
                                        <tr id={`audit-${e.id}`} hidden={open() !== e.id} class="audit-detail">
                                            <td colspan={4}>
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
                </Show>
            </Show>
            <Show when={next()}>
                <div>
                    <button type="button" class="button" aria-disabled={busy() ? 'true' : undefined} data-ui="audit-more" onClick={() => !busy() && void fetchPage(true)}>
                        {t('web.studio.audit.more')}
                    </button>
                </div>
            </Show>
        </>
    );
}
