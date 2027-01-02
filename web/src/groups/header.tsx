/**
 * A group's header for a member (docs/web-member-groups.md, "The header"):
 * its name, who may see it and how many are in it, what the viewer may do
 * there, and the group's sections, then the tabs its admins added
 * (profiles/added-tabs.tsx): the group's page's own header
 * (blocks/subject.tsx), the same on its timeline and on each section, read
 * from one copy of the group (store.ts).
 *
 * - One button says what pressing it does, by the viewer's standing and the
 *   group's join policy: Join, Ask to join, Cancel request, Leave. An
 *   invitation is a line of its own with Accept and Decline; a ban and an
 *   invite-only group say so instead of offering a button that would fail.
 * - Invite (for those `viewer.can_invite` says may), Group chat and Threads
 *   (for members) beside it; Edit group (its Settings, for those who may), Share,
 *   Leave and Report in the menu after them. The owner leaves only by giving the group away, so they have no Leave.
 *   Report, for everyone but its owner, asks with the dialog items are
 *   reported with (social/ask.tsx).
 * - Sections are links, each an address of its own; the current one is
 *   `aria-current`. Settings is there for those who may edit the group.
 *
 * Every write goes through api.ts; once it is answered the group is asked
 * for again, so what the header offers is always the API's word. Leaving
 * asks first; the dialogs are their own chunk (dialogs.tsx).
 */
import { createSignal, lazy, Loading, onSettled, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { ResolvedPage } from '../app/api';
import { patient } from '../app/chunks';
import { screen } from '../app/screen';
import { catalog, t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { navigate, type Where } from '../app/router';
import { can, suspended } from '../app/session';
import { addedTabs, Lead, type Subject } from '../blocks/subject';
import { HeadMenu } from '../member/head-menu';
import { drawing } from '../member/store';
import { changing } from '../profiles/added-tabs';
import { coverButton } from '../profiles/cover-button';
import type { MenuEntry } from '../ui/menu';
import * as api from './api';
import { sectionPath, type Section } from './routes';
import { groupMay, joined, left, sections, standing, type Group } from './model';
import { groupOf, keepGroup } from './store';
import { channelsPath } from '../threads/routes';
import './groups.css';

const Dialogs = lazy(patient(() => import('./dialogs').then((m) => ({ default: m.GroupDialog }))));
const Report = lazy(patient(() => import('../social/ask').then((m) => ({ default: m.Ask }))));

export type Asking = 'leave' | 'share' | 'invite';

/** A group's picture, or its first letter. */
export function GroupMark(props: { name: string; picture?: string | null; size?: 'large' }): JSX.Element {
    return (
        <span class={`group-mark${props.size ? ' ' + props.size : ''}`} aria-hidden="true">
            <Show when={props.picture} fallback={(props.name.trim()[0] ?? '?').toUpperCase()}>
                <img src={`${props.picture}?size=thumb`} alt="" />
            </Show>
        </span>
    );
}

/** A day in the member's language. */
export function dateWords(at: string, timeZone?: string): string {
    try {
        return new Intl.DateTimeFormat(catalog()?.locale ?? 'en', { dateStyle: 'medium', timeZone }).format(new Date(at));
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

export type HeaderProps = {
    group: Group;
    /** The section shown; null on a tab its admins added. */
    section: () => Section | null;
    refresh?: (then?: () => void) => void;
    /** Where the page is shown, and the page, which carries the added tabs. */
    at: Where;
    page: () => ResolvedPage;
    /** The page read again after its tabs changed. */
    changed: () => Promise<void>;
    /** A newer copy of the page held back while its cover was being changed, drawn. */
    catchUp: (then?: () => void) => void;
    /** Draws the page's header with this group in it. */
    draw: (subject: Subject) => JSX.Element;
};

export function GroupHeader(props: HeaderProps): JSX.Element {
    // Back draws the page as this tab held it, which may be older than what a write here answered since.
    if (!drawing.back || !groupOf(props.group.id)) keepGroup(props.group);
    const g = () => groupOf(props.group.id) ?? props.group;
    const may = () => groupMay(g(), suspended());
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [asking, setAsking] = createSignal<Asking | null>(null);
    const [reporting, setReporting] = createSignal(false);
    const root = () => document.querySelector<HTMLElement>('[data-ui="group-header"]');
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
        queueMicrotask(() => root()?.querySelector<HTMLElement>(focus)?.focus());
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
            '[data-ui="group-join"], [data-ui="group-leave"], [data-ui="menu-trigger"]',
        );
    const leave = (words: string) =>
        write(
            async () => {
                await api.leave(g().id);
                return left(g());
            },
            words,
            '[data-ui="group-join"], [data-ui="menu-trigger"]',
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
        root()?.querySelector<HTMLElement>(selector)?.focus();
    });

    const waiting = () => (busy() ? 'true' : undefined);
    const s = () => standing(g());
    /** Its members', on a site that has threads: the permission is there only then. */
    const threads = () => may().chat && can('threads.post');
    const trigger = () => root()?.querySelector<HTMLElement>('[data-ui="menu-trigger"]') ?? null;
    /** Compact, the menu has what the line gives up: the invitation's Decline, and on a phone the chat beside Invite. */
    const entries = (compact: boolean): MenuEntry[] => [
        ...(g().viewer?.can_edit || g().viewer?.can_delete ? [{ kind: 'link', href: sectionPath(g().id, 'settings'), label: t('web.groups.edit') } as const] : []),
        ...(compact && s().kind === 'invited' ? [{ kind: 'action', value: 'decline', label: t('web.groups.decline') } as const] : []),
        ...(compact && may().chat && may().invite && screen() === 'phone' ? [{ kind: 'action', value: 'chat', label: t('web.groups.chat') } as const] : []),
        ...(compact && threads() && may().invite && screen() === 'phone' ? [{ kind: 'link', href: channelsPath(g().id), label: t('web.threads.title') } as const] : []),
        { kind: 'action', value: 'share', label: t('web.groups.share') },
        ...(may().leave === 'leave' ? [{ kind: 'action', value: 'leave', label: t('web.groups.leave'), destructive: true } as const] : []),
        ...(!can('social.report') || (g().viewer?.status === 'active' && g().viewer?.role === 'owner') ? [] : [{ kind: 'action', value: 'report', label: t('web.social.report') } as const]),
    ];
    const onMenu = (value: string) => {
        opener = trigger();
        if (value === 'report') setReporting(true);
        else if (value === 'decline') void leave(t('web.groups.declined'));
        else if (value === 'chat') void openChat();
        else setAsking(value as Asking);
    };

    const cover = coverButton({
        of: () => g().id,
        may: () => g().viewer?.can_edit === true,
        onAnswer: (now) => void keepGroup({ ...g(), ...now }),
        changed: props.changed,
        catchUp: props.catchUp,
    });

    const subject: Subject = {
        kind: 'group',
        id: g().id,
        standing: () => s().kind,
        cover: () => g().cover && `${g().cover}?size=large`,
        onCover: cover.onCover,
        lead: () => (
            <Lead kind="group" name={g().display_name} picture={g().avatar}>
                <span data-ui="group-visibility" data-visibility={g().visibility}>
                    {visibilityWords(g())}
                </span>
                <a href={sectionPath(g().id, 'members')} data-ui="group-count">
                    {t('web.groups.members', { count: g().member_count })}
                </a>
                <Show when={g().viewer?.status === 'active' ? g().viewer?.role : null}>
                    {(role) => (
                        <span data-ui="group-role">
                            {t(`web.groups.role.${role()}`)}
                        </span>
                    )}
                </Show>
                <Show when={may().leave === 'cancel'}>
                    <span data-ui="group-pending">{t('web.groups.pending')}</span>
                </Show>
            </Lead>
        ),
        actions: (size) => (
            <div class="page-head-group" role="group" aria-label={t('web.groups.actions')} data-ui="group-actions">
                {/* An invitation is answered under the title; compact, which has no room for it, here and in the menu. */}
                <Show when={may().join && (s().kind !== 'invited' || size() === 'mini')}>
                    <button type="button" class={`button primary ${size()}`} data-ui="group-join" data-join={may().join ?? undefined} aria-disabled={waiting()} onClick={() => void join()}>
                        {t(s().kind === 'invited' ? 'web.groups.accept' : may().join === 'ask' ? 'web.groups.ask' : 'web.groups.join')}
                    </button>
                </Show>
                <Show when={may().leave === 'cancel'}>
                    <button type="button" class={`button ${size()}`} data-ui="group-leave" data-leave="cancel" aria-disabled={waiting()} onClick={() => void leave(t('web.groups.withdrawn'))}>
                        {t('web.groups.cancel_request')}
                    </button>
                </Show>
                <Show when={may().chat}>
                    <button type="button" class={`button ${size()}`} data-ui="group-chat" data-secondary={may().invite ? '' : undefined} aria-disabled={waiting()} onClick={() => void openChat()}>
                        {t('web.groups.chat')}
                    </button>
                </Show>
                <Show when={threads()}>
                    <a class={`button ${size()}`} data-ui="group-threads" data-secondary={may().invite ? '' : undefined} href={channelsPath(g().id)}>
                        {t('web.threads.title')}
                    </a>
                </Show>
                <Show when={may().invite}>
                    <button type="button" class={`button primary ${size()}`} data-ui="group-invite" aria-haspopup="dialog" onClick={(e) => ask('invite', e)}>
                        {t('web.groups.invite')}
                    </button>
                </Show>
                <HeadMenu label={t('web.groups.actions')} size={size()} entries={entries(size() === 'mini')} onAction={onMenu} />
            </div>
        ),
        under: () => (
            <>
                <Show when={s().kind === 'invited'}>
                    <div class="group-invitation" data-ui="group-invitation">
                        <p>{t('web.groups.invited')}</p>
                        <div class="actions start">
                            <Show when={may().join}>
                                <button type="button" class="button primary" data-ui="group-join" aria-disabled={waiting()} onClick={() => void join()}>
                                    {t('web.groups.accept')}
                                </button>
                            </Show>
                            <button type="button" class="button" data-ui="group-leave" aria-disabled={waiting()} onClick={() => void leave(t('web.groups.declined'))}>
                                {t('web.groups.decline')}
                            </button>
                        </div>
                    </div>
                </Show>
                <Show when={s().kind === 'banned'}>
                    <p class="page-head-note" data-ui="group-banned">
                        {t('problem.banned')}
                    </p>
                </Show>
                <Show when={s().kind === 'outside' && g().join_policy === 'invite'}>
                    <p class="page-head-note" data-ui="group-invite-only">
                        {t('problem.invitation_required')}
                    </p>
                </Show>
                <Show when={error()}>
                    <p class="form-error" role="alert" data-ui="group-error">
                        {problemText(error())}
                    </p>
                </Show>
            </>
        ),
        tabs: () => [
            ...sections(g()).map((section) => ({ id: section, href: sectionPath(g().id, section), label: t(`web.groups.section.${section}`), current: section === props.section() })),
            ...addedTabs(props.page(), props.at.pathname),
        ],
        label: () => t('web.groups.sections'),
        ...changing({ id: g().id, page: sectionPath(g().id, 'timeline'), items: () => props.page().profile_tabs?.items ?? [], may: () => g().viewer?.can_edit === true, changed: props.changed }),
    };

    return (
        <>
            {props.draw(subject)}
            {cover.Dialog()}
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
        </>
    );
}
