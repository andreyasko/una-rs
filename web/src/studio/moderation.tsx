/**
 * Studio > Moderation (`listOpenReports`): open reports of everything people
 * write that may be reported (items and comments, people and organizations,
 * groups, messages), oldest first, a page at a time by its cursor, one type
 * at a time if the moderator picks one. Each says why it was reported, by
 * whom and how many times, and shows what una-rs lets the moderator see of
 * it: its title or name, its words, who wrote it and a link to its page. A
 * message's words are private to its conversation: una-rs sends them only
 * under an open elevation of `messages.moderate` (`sealed_by` names it), and
 * the screen says so instead.
 *
 * The buttons are the report's `actions`: Dismiss, and what its subject
 * allows (Hide an item, Delete an item, a comment, a message or a group).
 * Delete asks first. una-rs resolves every open report of the subject at
 * once, and records it in the audit log; the list is asked for again after.
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, Problem, type Schemas } from '../app/api';
import { send } from '../app/send';
import { catalog, has, t } from '../app/i18n';
import { notify } from '../app/notify';
import { Prompt } from '../ui/dialog';
import { ChoiceControl } from '../ui/form-controls';
import { sendEach } from './bulk';
import { ProblemNote, when } from './load';
import { ManageBulkBar } from './manage';
import { asksFirst, destructive, onePerSubject, TYPES } from './reports';
import { Busy } from '../ui/wait';

type Report = Schemas['OpenReport'];
type Action = Schemas['ReportResolution'];
type Page = { items: Report[]; next_cursor?: string | null };

/** A subject's kind in words: a content kind's (`web.kind.*`), else the queue's own, else its name. */
export function kindWords(kind: string): string {
    if (has(`web.studio.moderation.kind.${kind}`)) return t(`web.studio.moderation.kind.${kind}`);
    if (has(`web.kind.${kind}`)) return t(`web.kind.${kind}`);
    return kind;
}

export function Moderation(): JSX.Element {
    const [items, setItems] = createSignal<Report[]>([]);
    const [next, setNext] = createSignal<string | null>(null);
    const [type, setType] = createSignal('');
    const [busy, setBusy] = createSignal(false);
    const [loaded, setLoaded] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [asking, setAsking] = createSignal<{ report: Report; opener: HTMLElement } | null>(null);
    const [selected, setSelected] = createSignal<Set<string>>(new Set());
    const locale = () => catalog()?.locale ?? 'en';
    let asked = 0;

    const fetchPage = async (kind: string, more: boolean) => {
        const ask = ++asked;
        setBusy(true);
        try {
            const p = new URLSearchParams({ limit: '25' });
            if (kind) p.set('subject_type', kind);
            if (more && next()) p.set('cursor', next()!);
            const page = await get<Page>(`/moderation/reports?${p}`);
            if (ask !== asked) return;
            setItems(more ? [...items(), ...page.items] : page.items);
            setNext(page.next_cursor ?? null);
            setLoaded(true);
            if (!more) setSelected(new Set<string>());
        } catch (e) {
            if (ask === asked) setError(e);
        } finally {
            if (ask === asked) setBusy(false);
        }
    };
    queueMicrotask(() => void fetchPage('', false));

    const narrow = (kind: string) => {
        setType(kind);
        setError(null);
        void fetchPage(kind, false);
    };

    const resolve = async (report: Report, action: Action) => {
        if (busy()) return;
        setBusy(true);
        setError(null);
        try {
            await send('POST', `/moderation/reports/${encodeURIComponent(report.id)}/resolve`, { action });
            notify({ title: t(`web.studio.moderation.done.${action}`), kind: 'success' });
        } catch (e) {
            setError(e);
        } finally {
            setBusy(false);
        }
        await fetchPage(type(), false);
    };
    const toggleSelected = (id: string) =>
        setSelected((prev) => {
            const next = new Set(prev);
            if (next.has(id)) next.delete(id);
            else next.add(id);
            return next;
        });
    const dismissSelected = async () => {
        const ids = onePerSubject(items(), selected());
        if (ids.length === 0 || busy()) return;
        setBusy(true);
        setError(null);
        const failure = await sendEach(ids, (id) =>
            send('POST', `/moderation/reports/${encodeURIComponent(id)}/resolve`, { action: 'dismiss' }).catch((e: unknown) => {
                // No longer open: another moderator closed it since the list was read.
                if (!(e instanceof Problem && e.status === 404)) throw e;
            }),
        );
        if (failure) setError(failure.error);
        else notify({ title: t('web.studio.moderation.done.dismiss'), kind: 'success' });
        setBusy(false);
        await fetchPage(type(), false);
    };
    const press = (report: Report, action: Action, e: MouseEvent) => {
        if (asksFirst(action)) setAsking({ report, opener: e.currentTarget as HTMLElement });
        else void resolve(report, action);
    };

    return (
        <>
            <section class="card">
                <div class="filters" role="search">
                    <ChoiceControl
                        id="moderation-type"
                        ui="moderation-type"
                        label={t('web.studio.moderation.type')}
                        none={t('web.studio.moderation.type.all')}
                        size="small"
                        choices={TYPES.map((k) => ({ value: k, label: t(`web.studio.moderation.type.${k}`) }))}
                        value={type()}
                        onChange={narrow}
                    />
                </div>
            </section>
            <ProblemNote error={error()} ui="moderation-error" />
            <Show when={loaded()} fallback={<div class="card" aria-busy="true"><Busy>{t('web.pending')}</Busy></div>}>
                <Show when={items().length > 0} fallback={<p class="card muted" data-ui="moderation-empty">{t('web.studio.moderation.empty')}</p>}>
                    <ManageBulkBar count={selected().size} onClear={() => setSelected(new Set<string>())}>
                        <button type="button" class="button small" data-ui="moderation-bulk-dismiss" aria-disabled={busy() ? 'true' : undefined} onClick={() => void dismissSelected()}>
                            {t('web.studio.moderation.action.dismiss')}
                        </button>
                    </ManageBulkBar>
                    <ul class="moderation-list" aria-busy={busy() ? 'true' : undefined} data-ui="moderation-reports">
                        <For each={items()}>
                            {(r) => (
                                <li class="card moderation-report" data-ui="moderation-report" data-id={r.id} data-type={r.subject_type} data-target={r.target_id} data-selected={selected().has(r.id) ? 'true' : undefined}>
                                    <p class="moderation-head">
                                        <input
                                            type="checkbox"
                                            class="manage-check"
                                            aria-label={t('web.manage.select_row', { name: r.subject.title || kindWords(r.subject.kind) })}
                                            checked={selected().has(r.id)}
                                            onChange={() => toggleSelected(r.id)}
                                        />
                                        <span class="u-pill" data-ui="moderation-kind">
                                            {kindWords(r.subject.kind)}
                                        </span>
                                        <strong data-ui="moderation-reason">{has(`web.report.reason.${r.reason}`) ? t(`web.report.reason.${r.reason}`) : r.reason}</strong>
                                        <Show when={r.reports_on_target > 1}>
                                            <span class="u-pill accent" data-ui="moderation-count">
                                                {t('web.studio.moderation.count', { count: r.reports_on_target })}
                                            </span>
                                        </Show>
                                        <span class="muted nowrap">{when(r.created_at, locale())}</span>
                                    </p>
                                    <Show when={!r.subject.gone} fallback={<p class="muted" data-ui="moderation-gone">{t('web.studio.moderation.gone')}</p>}>
                                        <div class="moderation-subject" data-ui="moderation-subject">
                                            <Show when={r.subject.title}>
                                                <p class="moderation-title">{r.subject.title}</p>
                                            </Show>
                                            <Show when={r.subject.text}>
                                                <p class="moderation-text" data-ui="moderation-text">
                                                    {r.subject.text}
                                                </p>
                                            </Show>
                                            <Show when={r.subject.sealed_by}>
                                                {(permission) => (
                                                    <p class="notice" role="note" data-ui="moderation-sealed">
                                                        {t('web.studio.moderation.sealed', { permission: permission() })}
                                                    </p>
                                                )}
                                            </Show>
                                            <p class="muted">
                                                <Show when={r.subject.author}>
                                                    {(a) => <span data-ui="moderation-author">{t('web.studio.moderation.author', { name: a().display_name })} </span>}
                                                </Show>
                                                <Show when={r.subject.path}>
                                                    {(path) => (
                                                        <a href={path()} data-ui="moderation-open">
                                                            {t('web.studio.moderation.open')}
                                                        </a>
                                                    )}
                                                </Show>
                                            </p>
                                        </div>
                                    </Show>
                                    <p class="muted" data-ui="moderation-by">
                                        {t('web.studio.moderation.by', { name: r.reporter?.display_name ?? r.reporter_id })}
                                    </p>
                                    <Show when={r.note}>
                                        <blockquote class="moderation-note" data-ui="moderation-note">
                                            {r.note}
                                        </blockquote>
                                    </Show>
                                    <div class="actions start" role="group" aria-label={t('web.studio.moderation.actions')}>
                                        <For each={r.actions}>
                                            {(action) => (
                                                <button
                                                    type="button"
                                                    class={`button${destructive(action) ? ' danger' : ''}`}
                                                    data-ui="moderation-action"
                                                    data-action={action}
                                                    aria-disabled={busy() ? 'true' : undefined}
                                                    aria-haspopup={asksFirst(action) ? 'dialog' : undefined}
                                                    onClick={(e) => press(r, action, e)}
                                                >
                                                    {t(`web.studio.moderation.action.${action}`)}
                                                </button>
                                            )}
                                        </For>
                                    </div>
                                </li>
                            )}
                        </For>
                    </ul>
                </Show>
            </Show>
            <Show when={next()}>
                <div>
                    <button type="button" class="button" aria-disabled={busy() ? 'true' : undefined} data-ui="moderation-more" onClick={() => !busy() && void fetchPage(type(), true)}>
                        {t('web.studio.moderation.more')}
                    </button>
                </div>
            </Show>
            <Show when={asking()}>{(a) => <AskDelete opener={a().opener} onAnswer={(yes) => {
                setAsking(null);
                if (yes) void resolve(a().report, 'delete');
            }} />}</Show>
        </>
    );
}

/** "Delete this?", before a delete that goes for everyone. */
function AskDelete(props: { opener: HTMLElement; onAnswer: (yes: boolean) => void }): JSX.Element {
    const [open, setOpen] = createSignal(true);
    let yes = false;
    const close = (answer: boolean) => {
        yes = answer;
        setOpen(false);
    };
    return (
        <Prompt
            open={open()}
            title={t('web.studio.moderation.ask.delete')}
            description={t('web.studio.moderation.ask.delete.text')}
            closeLabel={t('web.close')}
            initialFocus='[data-ui="moderation-ask-cancel"]'
            finalFocus={props.opener}
            onDismiss={() => close(false)}
            onSettled={(isOpen) => isOpen || props.onAnswer(yes)}
        >
            <div class="actions" data-ui="moderation-ask">
                <button type="button" class="button" data-ui="moderation-ask-cancel" onClick={() => close(false)}>
                    {t('web.cancel')}
                </button>
                <button type="button" class="button danger" data-ui="moderation-ask-confirm" onClick={() => close(true)}>
                    {t('web.studio.moderation.action.delete')}
                </button>
            </div>
        </Prompt>
    );
}
