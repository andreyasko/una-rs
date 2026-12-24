/**
 * A group's header for a member (docs/web-member-groups.md, "The header"):
 * its name, who may see it and how many are in it, what the viewer may do
 * there, and the group's sections. The same header is on the timeline (the
 * layout's page, in place of its `groups.view` block) and on each section
 * the app shows itself, read from one copy of the group (store.ts).
 *
 * - One button says what pressing it does, by the viewer's standing and the
 *   group's join policy: Join, Ask to join, Cancel request, Leave. An
 *   invitation is a line of its own with Accept and Decline; a ban and an
 *   invite-only group say so instead of offering a button that would fail.
 * - Invite (for those `viewer.can_invite` says may), Share and Group chat
 *   (for members) beside it. The owner leaves only by giving the group
 *   away, so they have no Leave. Report, for everyone but its owner, asks
 *   with the dialog items are reported with (social/ask.tsx).
 * - Sections are links, each an address of its own; the current one is
 *   `aria-current`. Settings is there for those who may edit the group.
 *
 * Every write goes through api.ts; once it is answered the group is asked
 * for again, so what the header offers is always the API's word. Leaving
 * asks first; the dialogs are their own chunk (dialogs.tsx).
 */
import { createSignal, For, lazy, Loading, onSettled, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { patient } from '../app/chunks';
import { catalog, t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { arrival, navigate } from '../app/router';
import { can } from '../app/session';
import * as api from './api';
import { sectionPath, type Section } from './routes';
import { groupMay, joined, left, sections, standing, type Group } from './model';
import { groupOf, keepGroup } from './store';
import './groups.css';

const Dialogs = lazy(patient(() => import('./dialogs').then((m) => ({ default: m.GroupDialog }))));
const Report = lazy(patient(() => import('../social/ask').then((m) => ({ default: m.Ask }))));

export type Asking = 'leave' | 'share' | 'invite';

/** A group's first letter, where its picture would be. */
export function GroupMark(props: { name: string; size?: 'large' }): JSX.Element {
    return (
        <span class={`group-mark${props.size ? ' ' + props.size : ''}`} aria-hidden="true">
            {(props.name.trim()[0] ?? '?').toUpperCase()}
        </span>
    );
}

/** A day in the member's language. */
export function dateWords(at: string): string {
    try {
        return new Intl.DateTimeFormat(catalog()?.locale ?? 'en', { dateStyle: 'medium' }).format(new Date(at));
    } catch {
        return at.slice(0, 10);
    }
}

/** Who may see the group, in the words of its form. */
export const visibilityWords = (g: Pick<Group, 'visibility'>) => t(`form.groups.visibility.${g.visibility}`);

/**
 * Asks the API for the group again and keeps its answer: after a write, what the header offers is what the
 * server says the viewer may do now.
 */
export async function refresh(id: string): Promise<Group | null> {
    try {
        return keepGroup(await api.group(id));
    } catch {
        return null;
    }
}

/** Where focus goes in the header drawn after the page is read again for a write of the one before. */
let refocus: { group: string; selector: string } | null = null;

export function GroupHeader(props: { group: Group; section: Section; refresh?: (then?: () => void) => void }): JSX.Element {
    // A page reached by Back is as this tab held it, which may be older than what a write here answered since.
    if (!arrival.back || !groupOf(props.group.id)) keepGroup(props.group);
    const g = () => groupOf(props.group.id) ?? props.group;
    const may = () => groupMay(g());
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [asking, setAsking] = createSignal<Asking | null>(null);
    const [reporting, setReporting] = createSignal(false);
    let root: HTMLElement | undefined;
    let opener: HTMLElement | null = null;
    /** Membership writes made here: only the last one's group is kept. */
    let writes = 0;

    const ask = (what: Asking, e: MouseEvent) => {
        opener = e.currentTarget as HTMLElement;
        setAsking(what);
    };

    /** A membership write: shown at once, the group asked for again after; the page read again when what a member sees changed. */
    async function write(run: () => Promise<Group>, done: string, focus: string) {
        if (busy()) return;
        setBusy(true);
        setError(null);
        const mine = ++writes;
        const before = g().viewer?.status === 'active';
        try {
            keepGroup(await run());
        } catch (e) {
            setError(e);
            return;
        } finally {
            // The write is done: the next press is the member's, even while the group is asked for again.
            setBusy(false);
        }
        notify({ title: done, kind: 'success' });
        // The button pressed is replaced by another: focus goes to the one there now.
        queueMicrotask(() => root?.querySelector<HTMLElement>(focus)?.focus());
        const now = await api.group(g().id).catch(() => null);
        // An answer to a write pressed since is newer than this one.
        if (mine !== writes || !now) return;
        keepGroup(now);
        // What a member sees changed (a closed group's timeline): the page is read again, and focus goes to the
        // same button in the header it draws.
        if (before !== (now.viewer?.status === 'active') && props.refresh) {
            refocus = { group: now.id, selector: focus };
            props.refresh();
        }
    }

    const join = () =>
        write(
            async () => {
                const r = await api.join(g().id);
                return joined(g(), r.status);
            },
            may().join === 'ask' ? t('web.groups.requested') : t('web.groups.joined'),
            '[data-ui="group-join"], [data-ui="group-leave"]',
        );
    const leave = (words: string) =>
        write(
            async () => {
                await api.leave(g().id);
                return left(g());
            },
            words,
            '[data-ui="group-join"], [data-ui="group-share"]',
        );

    const openChat = async () => {
        if (busy()) return;
        setBusy(true);
        setError(null);
        try {
            const c = await api.conversation(g().id);
            navigate(`/messages/${c.id}`);
        } catch (e) {
            setError(e);
        } finally {
            setBusy(false);
        }
    };

    onSettled(() => {
        if (refocus?.group !== props.group.id) return;
        const selector = refocus.selector;
        refocus = null;
        root?.querySelector<HTMLElement>(selector)?.focus();
    });

    const waiting = () => (busy() ? 'true' : undefined);
    const s = () => standing(g());
    const label = () => `group-name-${g().id}`;

    return (
        <header class="group-header block" data-ui="group-header" data-id={g().id} data-standing={s().kind} aria-labelledby={label()} ref={(el: HTMLElement) => (root = el)}>
            <div class="group-top">
                <GroupMark name={g().display_name} size="large" />
                <div class="group-words">
                    <h1 id={label()}>{g().display_name}</h1>
                    <Show when={g().handle}>
                        <p class="handle">@{g().handle}</p>
                    </Show>
                    <p class="group-facts">
                        <span class="chip" data-ui="group-visibility" data-visibility={g().visibility}>
                            {visibilityWords(g())}
                        </span>
                        <a href={sectionPath(g().id, 'members')} data-ui="group-count">
                            {t('web.groups.members', { count: g().member_count })}
                        </a>
                        <Show when={g().viewer?.status === 'active' ? g().viewer?.role : null}>
                            {(role) => (
                                <span class="chip accent" data-ui="group-role">
                                    {t(`web.groups.role.${role()}`)}
                                </span>
                            )}
                        </Show>
                    </p>
                </div>
            </div>
            <Show when={s().kind === 'invited'}>
                <div class="group-invitation" data-ui="group-invitation">
                    <p>{t('web.groups.invited')}</p>
                    <div class="actions start">
                        <button type="button" class="button primary" data-ui="group-join" aria-disabled={waiting()} onClick={() => void join()}>
                            {t('web.groups.accept')}
                        </button>
                        <button type="button" class="button" data-ui="group-leave" aria-disabled={waiting()} onClick={() => void leave(t('web.groups.declined'))}>
                            {t('web.groups.decline')}
                        </button>
                    </div>
                </div>
            </Show>
            <div class="group-actions" role="group" aria-label={t('web.groups.actions')} data-ui="group-actions">
                <Show when={s().kind !== 'invited' && may().join}>
                    <button type="button" class="button primary" data-ui="group-join" data-join={may().join ?? undefined} aria-disabled={waiting()} onClick={() => void join()}>
                        {may().join === 'ask' ? t('web.groups.ask') : t('web.groups.join')}
                    </button>
                </Show>
                <Show when={may().leave === 'cancel'}>
                    <button type="button" class="button" data-ui="group-leave" data-leave="cancel" aria-disabled={waiting()} onClick={() => void leave(t('web.groups.withdrawn'))}>
                        {t('web.groups.cancel_request')}
                    </button>
                    <span class="muted" data-ui="group-pending">
                        {t('web.groups.pending')}
                    </span>
                </Show>
                <Show when={s().kind === 'banned'}>
                    <span class="muted" data-ui="group-banned">
                        {t('problem.banned')}
                    </span>
                </Show>
                <Show when={s().kind === 'outside' && may().join === null}>
                    <span class="muted" data-ui="group-invite-only">
                        {t('problem.invitation_required')}
                    </span>
                </Show>
                <Show when={may().invite}>
                    <button type="button" class="button" data-ui="group-invite" aria-haspopup="dialog" onClick={(e) => ask('invite', e)}>
                        {t('web.groups.invite')}
                    </button>
                </Show>
                <Show when={may().chat}>
                    <button type="button" class="button" data-ui="group-chat" aria-disabled={waiting()} onClick={() => void openChat()}>
                        {t('web.groups.chat')}
                    </button>
                </Show>
                <button type="button" class="button" data-ui="group-share" aria-haspopup="dialog" onClick={(e) => ask('share', e)}>
                    {t('web.groups.share')}
                </button>
                <Show when={may().leave === 'leave'}>
                    <button type="button" class="button" data-ui="group-leave" data-leave="leave" aria-haspopup="dialog" aria-disabled={waiting()} onClick={(e) => ask('leave', e)}>
                        {t('web.groups.leave')}
                    </button>
                </Show>
                <Show when={can('social.report') && !(g().viewer?.status === 'active' && g().viewer?.role === 'owner')}>
                    <button
                        type="button"
                        class="button"
                        data-ui="group-report"
                        aria-haspopup="dialog"
                        onClick={(e) => {
                            opener = e.currentTarget;
                            setReporting(true);
                        }}
                    >
                        {t('web.social.report')}
                    </button>
                </Show>
            </div>
            <Show when={error()}>
                <p class="form-error" role="alert" data-ui="group-error">
                    {problemText(error())}
                </p>
            </Show>
            <nav class="u-tabs group-sections" data-variant="capsule" aria-label={t('web.groups.sections')} data-ui="group-sections" data-vt-nav data-vt-indicator="none">
                <For each={sections(g())}>
                    {(section) => (
                        <a class="u-tab" href={sectionPath(g().id, section)} data-section={section} aria-current={section === props.section ? 'page' : undefined}>
                            <span>{t(`web.groups.section.${section}`)}</span>
                        </a>
                    )}
                </For>
            </nav>
            <Show when={reporting()}>
                <Loading>
                    <Report kind="report" what="item" id={g().id} subject={{ type: 'group', id: g().id }} opener={opener} onClosed={() => setReporting(false)} />
                </Loading>
            </Show>
            <Show when={asking()}>
                {(what) => (
                    <Loading>
                        <Dialogs
                            asking={what()}
                            group={g()}
                            opener={opener}
                            onLeave={() => leave(t('web.groups.left'))}
                            onClosed={() => setAsking(null)}
                        />
                    </Loading>
                )}
            </Show>
        </header>
    );
}
