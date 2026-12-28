/**
 * A group's members (`GET /groups/{id}/members`, newest first, a keyset
 * page at a time), and for its moderators the group's admin tools in the
 * same place (docs/web-member-groups.md, "Admin tools on the page"): who
 * asked to join (Approve and Decline on the row, the job done most), who
 * was invited (Withdraw) and who is banned (Unban), each list an address of
 * its own (`?status=pending`). A member's other actions are in their row's
 * menu, and only those the viewer's role allows (model.ts,
 * `memberActions`): a role below the viewer's own, the owner's to give,
 * remove and ban. Remove, ban and giving the group away ask first.
 *
 * Beside them, each member's row has the actions una-rs says it offers the
 * viewer (`actions`, from the `profile_row` menu Studio composes: Follow
 * by default; rows/actions.tsx).
 *
 * A row the write took out of the list leaves it, and focus goes to the
 * row after it (or the list's heading); the group is asked for again, so
 * its count and the viewer's own role (after giving the group away) are the
 * API's.
 */
import { createSignal, For, lazy, Loading, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { patient } from '../app/chunks';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { activeProfile } from '../app/session';
import { profileHref } from '../blocks/parts';
import { OnIntent } from '../frame/intent';
import { RowActions } from '../rows/actions';
import { PersonRow } from '../rows/person-row';
import type { MenuEntry } from '../ui/menu';
import * as api from './api';
import { sectionPath } from './routes';
import { dateWords, refresh } from './header';
import { addPage, memberActions, memberTabs, withoutRow, type Group, type Member, type MemberAction, type MemberStatus, type Paged } from './model';
import { Busy } from '../ui/wait';

const Confirm = lazy(patient(() => import('./confirm').then((m) => ({ default: m.Confirm }))));

const key = (m: Member) => m.profile.id;
/** What asks before it's done. */
const ASKS: MemberAction[] = ['remove', 'ban', 'make_owner'];

const Dots = () => (
    <svg viewBox="0 0 24 24" width="16" height="16" fill="currentColor" aria-hidden="true">
        <circle cx="5" cy="12" r="1.6" />
        <circle cx="12" cy="12" r="1.6" />
        <circle cx="19" cy="12" r="1.6" />
    </svg>
);

export function Members(props: { group: Group; status: MemberStatus }): JSX.Element {
    const tabs = () => memberTabs(!!props.group.viewer?.can_moderate);
    const status = () => (tabs().includes(props.status) ? props.status : 'active');
    return (
        <section class="group-section" data-ui="group-members" data-status={status()}>
            <h2 class="visually-hidden">{t('web.groups.section.members')}</h2>
            <Show when={tabs().length > 1}>
                <nav class="u-tabs group-tabs" data-variant="capsule" aria-label={t('web.groups.members.lists')} data-ui="group-member-tabs" data-vt-nav data-vt-indicator="none">
                    <For each={tabs()}>
                        {(s) => (
                            <a class="u-tab" href={`${sectionPath(props.group.id, 'members')}${s === 'active' ? '' : `?status=${s}`}`} data-status={s} aria-current={s === status() ? 'page' : undefined}>
                                <span>{t(`web.groups.members.${s}`)}</span>
                            </a>
                        )}
                    </For>
                </nav>
            </Show>
            <Show when={status()} keyed>
                {(s) => <MemberList group={props.group} status={s} />}
            </Show>
        </section>
    );
}

function MemberList(props: { group: Group; status: MemberStatus }): JSX.Element {
    const [list, setList] = createSignal<Paged<Member> | null>(null);
    const [failed, setFailed] = createSignal<unknown>(null);
    const [loading, setLoading] = createSignal(false);
    const [said, setSaid] = createSignal('');
    const [asking, setAsking] = createSignal<{ action: MemberAction; member: Member; opener: HTMLElement | null } | null>(null);
    const [working, setWorking] = createSignal<string | null>(null);
    const [refused, setRefused] = createSignal<{ id: string; error: unknown } | null>(null);
    let root: HTMLUListElement | undefined;
    /** Where focus goes once a row is gone; a dialog that asked first gives it there as it closes. */
    let next: HTMLElement | null = null;
    // The viewer's role, as the group the API answered says it: what each row offers follows it.
    const role = () => (props.group.viewer?.status === 'active' ? props.group.viewer.role : null);
    /** Someone suspended has their role still and can't use it, but an owner may give the group away. */
    const actionsOn = (m: Member) => memberActions(role(), self(), m).filter((a) => (a === 'make_owner' ? props.group.viewer?.can_delete : props.group.viewer?.can_moderate));
    const self = () => activeProfile()?.id;

    async function more(first = false) {
        if (loading()) return;
        setLoading(true);
        setFailed(null);
        try {
            const page = await api.members(props.group.id, props.status, first ? null : (list()?.next ?? null));
            const before = list()?.items.length ?? 0;
            setList(addPage(first ? { items: [], next: null } : (list() ?? { items: [], next: null }), page, key));
            if (!first) {
                setSaid(t('web.groups.members.loaded', { count: page.items.length }));
                // Focus follows to the first of them: the button has moved below.
                queueMicrotask(() => requestAnimationFrame(() => root?.querySelectorAll<HTMLElement>('[data-ui="group-member"] a.name')[before]?.focus()));
            }
        } catch (e) {
            setFailed(e);
        } finally {
            setLoading(false);
        }
    }
    queueMicrotask(() => void more(true));

    /** Takes the row out, and puts focus on the row that took its place, or on the list's tabs. */
    function leaveRow(id: string) {
        const rows = [...(root?.querySelectorAll<HTMLElement>('[data-ui="group-member"]') ?? [])];
        const at = rows.findIndex((r) => r.dataset.id === id);
        setList((l) => l && withoutRow(l, key, id));
        queueMicrotask(() => {
            const left = [...(root?.querySelectorAll<HTMLElement>('[data-ui="group-member"] a.name') ?? [])];
            next = left[Math.min(at, left.length - 1)] ?? document.querySelector<HTMLElement>('[data-ui="group-member-tabs"] a[aria-current]') ?? document.querySelector<HTMLElement>('[data-ui="group-sections"] a[aria-current]');
            next?.focus();
        });
    }

    /** Does `action` to `m`. A refusal is shown on the row, or, asked in a dialog, thrown for the dialog to show. */
    async function act(action: MemberAction, m: Member, asked = false) {
        if (working()) return;
        setWorking(m.profile.id);
        setRefused(null);
        const g = props.group.id;
        const p = m.profile.id;
        try {
            switch (action) {
                case 'approve':
                    await api.approve(g, p);
                    break;
                case 'decline':
                case 'withdraw':
                case 'remove':
                    await api.removeMember(g, p);
                    break;
                case 'ban':
                    await api.ban(g, p);
                    break;
                case 'unban':
                    await api.unban(g, p);
                    break;
                case 'make_owner':
                    await api.transfer(g, p);
                    break;
                default:
                    await api.setRole(g, p, action.slice('make_'.length) as 'admin' | 'moderator' | 'member');
            }
            notify({ title: t(`web.groups.member.done.${action}`, { name: m.profile.display_name }), kind: 'success' });
            if (action.startsWith('make_')) {
                const to = action === 'make_owner' ? 'owner' : (action.slice('make_'.length) as Member['role']);
                setList((l) => l && { ...l, items: l.items.map((x) => (x.profile.id === p ? { ...x, role: to } : action === 'make_owner' && x.role === 'owner' ? { ...x, role: 'admin' } : x)) });
                queueMicrotask(() => root?.querySelector<HTMLElement>(`[data-ui="group-member"][data-id="${CSS.escape(p)}"] a.name`)?.focus());
            } else leaveRow(p);
            await refresh(g);
        } catch (e) {
            if (asked) throw e;
            setRefused({ id: p, error: e });
        } finally {
            setWorking(null);
        }
    }

    const choose = (action: MemberAction, m: Member, opener: HTMLElement | null): void => {
        if (ASKS.includes(action)) setAsking({ action, member: m, opener });
        else void act(action, m);
    };
    const entries = (m: Member): MenuEntry[] =>
        actionsOn(m)
            .filter((a) => a !== 'approve' && a !== 'decline')
            .map((a) => ({ kind: 'action', value: a, label: t(`web.groups.member.${a}`), destructive: a === 'remove' || a === 'ban' }));

    return (
        <div class="group-member-list">
            <p class="visually-hidden" role="status" aria-live="polite">
                {said()}
            </p>
            <Show when={list()} fallback={<Show when={!failed()}><p class="muted" aria-busy="true"><Busy>{t('web.feed.loading')}</Busy></p></Show>}>
                {(l) => (
                    <Show when={l().items.length} fallback={<p class="muted" data-ui="group-members-empty">{t(`web.groups.members.empty.${props.status}`)}</p>}>
                        <ul class="group-people" ref={(el) => (root = el)} aria-busy={loading() ? 'true' : undefined}>
                            <For each={l().items}>
                                {(m) => {
                                    let row: HTMLLIElement | undefined;
                                    const actions = () => actionsOn(m);
                                    return (
                                        <PersonRow
                                            class="group-member"
                                            ui="group-member"
                                            linkClass="name"
                                            attrs={{ id: m.profile.id, role: m.role, vtRow: true }}
                                            ref={(el) => (row = el)}
                                            profile={m.profile}
                                            avatarSize="md"
                                            href={profileHref(m.profile)}
                                            subtitle={
                                                <>
                                                    <Show when={m.role !== 'member' && m.status === 'active'}>
                                                        <span class="chip" data-ui="group-member-role">
                                                            {t(`web.groups.role.${m.role}`)}
                                                        </span>
                                                    </Show>
                                                    <span>{t(`web.groups.members.since.${m.status}`, { date: dateWords(m.since) })}</span>
                                                </>
                                            }
                                            trailing={
                                                <span class="group-member-actions">
                                                    <Show when={m.actions?.length}>
                                                        <RowActions id={m.profile.id} name={m.profile.display_name} actions={m.actions} />
                                                    </Show>
                                                    <Show when={actions().includes('approve')}>
                                                        <button type="button" class="button small primary" data-ui="group-approve" aria-label={t('web.groups.member.approve_who', { name: m.profile.display_name })} aria-disabled={working() ? 'true' : undefined} onClick={() => void act('approve', m)}>
                                                            {t('web.groups.member.approve')}
                                                        </button>
                                                        <button type="button" class="button small" data-ui="group-decline" aria-label={t('web.groups.member.decline_who', { name: m.profile.display_name })} aria-disabled={working() ? 'true' : undefined} onClick={() => void act('decline', m)}>
                                                            {t('web.groups.member.decline')}
                                                        </button>
                                                    </Show>
                                                    <Show when={entries(m).length}>
                                                        <OnIntent
                                                            load={() => import('../ui/menu')}
                                                            arrows
                                                            button={(on) => (
                                                                <button type="button" class="button ghost icon small" data-ui="menu-trigger" aria-haspopup="menu" aria-expanded="false" aria-label={t('web.groups.member.more', { name: m.profile.display_name })} {...on}>
                                                                    <Dots />
                                                                </button>
                                                            )}
                                                        >
                                                            {(mod, focus) => (
                                                                <mod.Menu
                                                                    trigger={<Dots />}
                                                                    label={t('web.groups.member.more', { name: m.profile.display_name })}
                                                                    triggerClass="button ghost icon small"
                                                                    entries={entries(m)}
                                                                    onAction={(v) => choose(v as MemberAction, m, row?.querySelector<HTMLElement>('[data-ui="menu-trigger"]') ?? null)}
                                                                    openOnMount={focus}
                                                                    pendingLabel={t('web.pending')}
                                                                />
                                                            )}
                                                        </OnIntent>
                                                    </Show>
                                                </span>
                                            }
                                            below={
                                                <Show when={refused()?.id === m.profile.id}>
                                                    <span class="field-error" role="alert" data-ui="group-member-error">
                                                        {problemText(refused()?.error)}
                                                    </span>
                                                </Show>
                                            }
                                        />
                                    );
                                }}
                            </For>
                        </ul>
                    </Show>
                )}
            </Show>
            <Show when={failed()}>
                <p class="form-error" role="alert" data-ui="group-members-error">
                    {problemText(failed())}
                </p>
            </Show>
            <Show when={list()?.next || failed()}>
                <div class="feed-more">
                    <button type="button" class="button" data-ui="group-members-more" aria-disabled={loading() ? 'true' : undefined} onClick={() => void more(list() === null)}>
                        {loading() ? <Busy>{t('web.feed.loading')}</Busy> : failed() ? t('web.retry') : t('web.groups.more')}
                    </button>
                </div>
            </Show>
            <Show when={asking()}>
                {(a) => (
                    <Loading>
                        <Confirm
                            title={t(`web.groups.member.ask.${a().action}`, { name: a().member.profile.display_name, group: props.group.display_name })}
                            text={t(`web.groups.member.ask.${a().action}.text`)}
                            confirm={t(`web.groups.member.${a().action}`)}
                            danger={a().action !== 'make_owner'}
                            opener={a().opener}
                            onConfirm={() => act(a().action, a().member, true)}
                            onClosed={() => {
                                setAsking(null);
                                if (next?.isConnected) next.focus();
                                next = null;
                            }}
                        />
                    </Loading>
                )}
            </Show>
        </div>
    );
}
