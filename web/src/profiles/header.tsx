/**
 * A profile's header for a signed-in member (docs/web-member-profiles.md):
 * the layout's `identity.profile` block as the page's header
 * (blocks/subject.tsx), with what the member may do there and the profile's
 * sections, then the tabs added to it (added-tabs.tsx), as its tabs.
 *
 * - **Someone else's profile.** Follow (a toggle), the friend control for
 *   where the two stand (Add friend, Cancel request, Accept and Decline, or
 *   Friends, ended from the menu), Message when una-rs says the profile may
 *   be contacted, and a menu: Share, Mute or Unmute, Unfriend, Block or
 *   Unblock, Report, and Feature for staff who may. What the viewer may do is
 *   `GET /profiles/{id}/connections`' word (its `viewer` and `can_contact`),
 *   asked once; a press shows at once (logic.ts, `after`), and that answer,
 *   asked again, settles it; a refusal puts back what was shown and a toast
 *   says why. Block and Unfriend ask first. A block, or its undoing, changes
 *   what the page may show, so the page is asked for again.
 * - **One's own.** Edit profile opens the editor in the page's main
 *   column (edit.tsx, member/page.tsx), and saved, the page is asked for again
 *   with what changed. A cover is changed on it too (cover-button.tsx).
 * - **Sections.** Timeline, About, Content, Followers, Following and Friends
 *   are links (paths under the page, `/people/12/followers`, address.ts)
 *   with the counts in their names; the
 *   page shows the one the address names in place of the timeline
 *   (sections.tsx). A profile the viewer may not see whole (`restricted`)
 *   has none of them.
 *
 * A lazy chunk: the member's page shows the guests' header until it comes.
 */
import { createSignal, For, lazy, Loading, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me, ResolvedPage } from '../app/api';
import { viaWorker } from '../app/realtime';
import { holdView, keepView } from '../app/views';
import { patient } from '../app/chunks';
import { screen } from '../app/screen';
import { copyLink } from '../app/copy';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import * as outbox from '../app/outbox';
import { problemText } from '../app/problems';
import type { Where } from '../app/router';
import { can, denied, mayShow } from '../app/session';
import { addedTabs, Lead, tabAt, type HeadTab, type Subject } from '../blocks/subject';
import { HeadMenu } from '../member/head-menu';
import type { MenuEntry } from '../ui/menu';
import * as api from './api';
import { changing } from './added-tabs';
import { coverButton } from './cover-button';
import { pageOf, sectionAt, sectionHref, type Section } from './address';
import { after, asksFirst, friendActions, friendship, messageHref, shareUrl, type Action, type Counts, type Relation } from './logic';
import './profiles.css';

const Confirm = lazy(patient(() => import('./ask').then((m) => ({ default: m.Confirm }))));
/** The report's dialog, the one items and comments ask with (social/ask.tsx). */
const Report = lazy(patient(() => import('../social/ask').then((m) => ({ default: m.Ask }))));

/** Presses whose button stays where it was and says what changed itself (`aria-pressed`, its words): no toast. */
const QUIET = new Set<Action>(['follow', 'unfollow', 'befriend', 'accept', 'cancel', 'decline']);

export type HeaderProps = {
    profile: api.Profile;
    me: Me;
    /** Asks for the page again; `then` runs once it is shown. */
    refresh: (then?: () => void) => void;
    /** Its connections as the page asked for them with this chunk (member/page.tsx, `prepare`), so the counts and the buttons are there when it is first drawn. */
    connections?: api.Connections | null;
    /** Where the page is shown, which stays while the page after it is being fetched. */
    at: Where;
    /** The page, which carries the tabs added to it. */
    page: () => ResolvedPage;
    /** The profile as the editor left it, or as Feature did. */
    onProfile: (p: api.Profile) => void;
    onEdit: () => void;
    /** The page read again after its tabs changed. */
    changed: () => Promise<void>;
    /** A newer copy of the page held back while its cover was being changed, drawn. */
    catchUp: (then?: () => void) => void;
    /** Draws the page's header with this profile in it. */
    draw: (subject: Subject) => JSX.Element;
};

export function ProfileHeader(props: HeaderProps): JSX.Element {
    const location = props.at;
    const profile = () => props.profile;
    const setProfile = (p: api.Profile) => props.onProfile(p);
    const [stored, setLinks] = createSignal<api.Connections | null>(props.connections ?? null);
    // A follow or unfollow the server doesn't have yet (the outbox's: offline, before a reload, in another tab) is
    // drawn as made, whatever was read meanwhile; refused, it isn't.
    const links = (): api.Connections | null => {
        const l = stored();
        const r = l?.viewer;
        if (!l || !r) return l;
        const mine = outbox.entries().filter((e) => e.kind === 'follow' && e.target === profile().id && e.state !== 'refused' && e.state !== 'void');
        const last = mine[mine.length - 1];
        if (!last) return l;
        const guess = after(r, { followers: l.followers, following: l.following, friends: l.friends }, last.method === 'DELETE' ? 'unfollow' : 'follow');
        return guess.relation.following === r.following ? l : { ...l, ...guess.counts, viewer: guess.relation };
    };
    /** They couldn't be read: nothing more is on its way. */
    const [unread, setUnread] = createSignal(false);
    const [busy, setBusy] = createSignal(false);
    const [asking, setAsking] = createSignal<Action | null>(null);
    const [reporting, setReporting] = createSignal(false);
    const root = () => document.querySelector<HTMLElement>('[data-ui="profile-header"]');
    let gone = false;
    onCleanup(() => (gone = true));

    const id = () => profile().id;
    /** One of the account's own profiles: nothing to follow or block, and it may be edited. */
    const mine = () => props.me.profiles.some((p) => p.id === id());
    const mayEdit = () => mine() || props.me.permissions.includes('identity.profiles.edit_any');
    const mayFeature = () => props.me.permissions.includes('identity.profiles.feature');
    const relation = (): Relation | null => links()?.viewer ?? null;
    /** A friend request that waits, and whose it is. */
    const asked = () => {
        const r = relation();
        const standing = r && friendship(r);
        return standing === 'sent' || standing === 'received' ? standing : null;
    };

    const load = () =>
        api.connections(id()).then(
            (c) => {
                if (gone) return;
                setLinks(c);
                // Kept as a view (docs/web-offline.md, "Pages from the store"): Back to this profile draws them with no request.
                if (viaWorker()) keepView('connections', id(), c);
            },
            () => {
                if (!gone) setUnread(true);
            },
        );
    if (!props.connections) void load();
    // Held while shown: the stream answers them when they differ from what is kept (what changed while the profile
    // wasn't shown), and goes on as before.
    if (viaWorker())
        onCleanup(
            holdView<api.Connections>('connections', props.profile.id, (now) => {
                if (!gone && now && !busy()) setLinks(now.data);
            }),
        );

    /** One press at a time: shown at once, then una-rs's word; a refusal puts back what was there. */
    const press = async (action: Action) => {
        const was = stored();
        const r = was?.viewer;
        if (busy() || !was || !r) return;
        if (asksFirst(action) && asking() !== action) {
            setAsking(action);
            return;
        }
        setBusy(true);
        const guess = after(r, { followers: was.followers, following: was.following, friends: was.friends } satisfies Counts, action);
        setLinks({ ...was, ...guess.counts, viewer: guess.relation });
        // One who may not follow again has no such button now: the menu beside it takes focus.
        if (action === 'unfollow' && denied('graph.connect')) focusMenu();
        try {
            // Kept for later (offline): drawn as made, and read again once it is sent.
            if ((await api.act(id(), action)) === api.QUEUED) return;
            if (action === 'block' || action === 'unblock') {
                // The ties as they are now, kept for the page drawn anew (its header starts from what is kept).
                await load();
                const name = profile().display_name;
                props.refresh(() => {
                    if (gone) focusMenu();
                    notify({ title: t(`web.profile.done.${action}`, { name }), kind: 'success' });
                });
                return;
            }
            await load();
            if (QUIET.has(action)) {
                // The friend control is drawn anew for where the two stand now: focus goes to it again.
                // Friends now, a phone's compact line has no room for it (ui/controls.css): the menu beside it takes focus.
                if (action !== 'follow' && action !== 'unfollow')
                    queueMicrotask(() => {
                        const control = root()?.querySelector<HTMLElement>('[data-ui="profile-friend"]');
                        if (control?.offsetParent) control.focus();
                        else focusMenu();
                    });
            } else notify({ title: t(`web.profile.done.${action}`, { name: profile().display_name }), kind: 'success' });
        } catch (e) {
            if (!gone) setLinks(was);
            const words = problemText(e);
            if (words) notify({ title: words, kind: 'error' });
        } finally {
            if (!gone) setBusy(false);
        }
    };

    const focusMenu = () => queueMicrotask(() => root()?.querySelector<HTMLElement>('[data-ui="menu-trigger"]')?.focus());

    const share = async () => {
        const url = shareUrl(window.location.origin, profile());
        if (typeof navigator.share !== 'function') return copyLink(url);
        try {
            await navigator.share({ url, title: profile().display_name });
        } catch (e) {
            // Closed without sharing: nothing to say.
            if ((e as Error)?.name === 'AbortError') return;
            notify({ title: t('web.profile.link_failed', { url }), kind: 'error' });
        }
    };

    const feature = async () => {
        if (busy()) return;
        const on = !profile().featured;
        setBusy(true);
        setProfile({ ...profile(), featured: on });
        try {
            await api.setFeatured(id(), on);
            notify({ title: t(on ? 'web.profile.done.feature' : 'web.profile.done.unfeature', { name: profile().display_name }), kind: 'success' });
        } catch (e) {
            setProfile({ ...profile(), featured: !on });
            const words = problemText(e);
            if (words) notify({ title: words, kind: 'error' });
        } finally {
            setBusy(false);
        }
    };

    const entries = (compact: boolean): MenuEntry[] => {
        const list: MenuEntry[] = [];
        const r = relation();
        // What a phone's compact line has no room for (`data-secondary`) is here meanwhile.
        if (compact && screen() === 'phone') {
            if (mayEdit() && !mine()) list.push({ kind: 'action', value: 'edit', label: t('web.profile.edit') });
            if (r && !mine() && !r.blocking) {
                for (const action of offeredFriend(friendship(r))) if (action !== 'accept') list.push({ kind: 'action', value: action, label: t(`web.profile.friend.${action}`) });
                if (links()?.can_contact) list.push({ kind: 'link', href: messageHref(id()), label: t('web.profile.message') });
            }
        }
        list.push({ kind: 'action', value: 'share', label: t('web.profile.share') });
        if (r && !mine()) {
            if (!r.blocking) list.push({ kind: 'action', value: r.muting ? 'unmute' : 'mute', label: t(r.muting ? 'web.profile.unmute' : 'web.profile.mute') });
            if (r.friends) list.push({ kind: 'action', value: 'unfriend', label: t('web.profile.unfriend'), destructive: true });
            list.push({ kind: 'action', value: r.blocking ? 'unblock' : 'block', label: t(r.blocking ? 'web.profile.unblock' : 'web.profile.block'), destructive: !r.blocking });
            if (can('social.report')) list.push({ kind: 'action', value: 'report', label: t('web.social.report') });
        }
        if (mayFeature()) list.push({ kind: 'action', value: 'feature', label: t(profile().featured ? 'web.profile.unfeature' : 'web.profile.feature') });
        return list;
    };
    const onMenu = (value: string) => {
        if (value === 'share') void share();
        else if (value === 'feature') void feature();
        else if (value === 'report') setReporting(true);
        else if (value === 'edit') props.onEdit();
        else void press(value as Action);
    };

    const section = () => sectionAt(location.pathname, location.search)?.section ?? null;
    const count = (s: Section) => {
        const c = links();
        return c && (s === 'followers' || s === 'following' || s === 'friends') ? c[s] : null;
    };
    const own: (Section | null)[] = [null, 'about', 'content', 'followers', 'following', 'friends'];
    const page = tabAt(location.pathname)?.page ?? pageOf(location.pathname);

    /** What the page shows: its own section, unless the address is an added tab's. */
    const added = () => addedTabs(props.page(), location.pathname);
    const tabs = (): HeadTab[] =>
        profile().restricted && !mine()
            ? []
            : [
                  ...own.map((s) => ({
                      id: s ?? 'timeline',
                      href: sectionHref(page, s),
                      label: t(`web.profile.section.${s ?? 'timeline'}`),
                      count: s && count(s),
                      current: s ? section() === s : !section() && !tabAt(location.pathname),
                  })),
                  ...added(),
              ];
    const waiting = () => (busy() ? 'true' : undefined);

    const shows = () => mayShow(profile());

    const cover = coverButton({
        of: id,
        // Its own account's: una-rs takes only that account's uploads for it, so staff who may edit it can't.
        may: () => mine() && shows(),
        onAnswer: (now) => setProfile({ ...profile(), ...now }),
        changed: props.changed,
        catchUp: props.catchUp,
    });

    const subject: Subject = {
        kind: 'profile',
        id: id(),
        cover: () => profile().cover && `${profile().cover}?size=large`,
        onCover: cover.onCover,
        lead: () => (
            <Lead kind="profile" name={profile().display_name} picture={profile().avatar} online={!mine() && (profile() as { online?: boolean }).online}>
                <Show when={profile().handle}>
                    <span class="handle">@{profile().handle}</span>
                </Show>
                <Show when={profile().featured}>
                    <span data-ui="profile-featured">
                        {t('web.profile.featured')}
                    </span>
                </Show>
                <Show when={relation()?.followed_by && !mine()}>
                    <span data-ui="profile-follows-you">
                        {t('web.profile.follows_you')}
                    </span>
                </Show>
                <Show when={!mine() && !relation()?.blocking && asked()}>
                    <span data-ui="profile-request">{t(asked() === 'sent' ? 'web.profile.request_sent' : 'web.profile.request_received')}</span>
                </Show>
            </Lead>
        ),
        actions: (size) => (
            <div class="page-head-group" role="group" aria-label={t('web.profile.actions')} data-ui="profile-actions" aria-busy={links() || unread() ? undefined : 'true'}>
                <Show when={mayEdit()}>
                    <button type="button" class={`button ${mine() ? 'primary ' : ''}${size()}`} data-ui="profile-edit" data-secondary={mine() ? undefined : ''} onClick={() => props.onEdit()}>
                        {t('web.profile.edit')}
                    </button>
                </Show>
                <Show when={!mine() && relation()}>
                    {(r) => (
                        <Show
                            when={!r().blocking}
                            fallback={
                                <button type="button" class={`button ${size()}`} data-ui="profile-unblock" aria-disabled={waiting()} onClick={() => void press('unblock')}>
                                    {t('web.profile.unblock')}
                                </button>
                            }
                        >
                            <Show when={r().following || !denied('graph.connect')}>
                                <button
                                    type="button"
                                    class={`button ${r().following ? '' : 'primary '}${size()}`}
                                    data-ui="profile-follow"
                                    aria-pressed={r().following ? 'true' : 'false'}
                                    aria-disabled={waiting()}
                                    onClick={() => void press(r().following ? 'unfollow' : 'follow')}
                                >
                                    {t(r().following ? 'web.profile.following' : 'web.profile.follow')}
                                </button>
                            </Show>
                            <FriendControl relation={r()} busy={busy()} size={size()} press={(a) => void press(a)} />
                            <Show when={links()?.can_contact}>
                                <a class={`button ${size()}`} data-ui="profile-message" data-secondary="" href={messageHref(id())}>
                                    {t('web.profile.message')}
                                </a>
                            </Show>
                        </Show>
                    )}
                </Show>
                <HeadMenu label={t('web.profile.more')} size={size()} entries={entries(size() === 'mini')} onAction={onMenu} />
            </div>
        ),
        under: () => (
            <>
                <Show when={profile().about}>
                    <p class="page-head-about">{profile().about}</p>
                </Show>
                <Show when={profile().restricted && !mine() && links() && !relation()?.blocking}>
                    <p class="page-head-note" data-ui="profile-private">
                        {t('web.profile.private')}
                    </p>
                </Show>
                <Show when={relation()?.blocking}>
                    <p class="page-head-note" role="note" data-ui="profile-blocking">
                        {t('web.profile.blocking', { name: profile().display_name })}
                    </p>
                </Show>
            </>
        ),
        tabs,
        label: () => t('web.profile.sections'),
        ...changing({ id: id(), page, items: () => props.page().profile_tabs?.items ?? [], may: () => mayEdit() && tabs().length > 0, mayWrite: shows, changed: props.changed }),
    };

    return (
        <>
            {props.draw(subject)}
            {cover.Dialog()}
            <Show when={reporting()}>
                <Loading>
                    <Report
                        kind="report"
                        what="item"
                        id={id()}
                        subject={{ type: 'profile', id: id() }}
                        opener={root()?.querySelector<HTMLElement>('[data-ui="menu-trigger"]') ?? null}
                        onClosed={() => setReporting(false)}
                    />
                </Loading>
            </Show>
            <Show when={asking()}>
                {(action) => (
                    <Loading>
                        <Confirm
                            action={action()}
                            name={profile().display_name}
                            opener={root()?.querySelector<HTMLElement>('[data-ui="menu-trigger"]') ?? null}
                            onAnswer={(yes) => {
                                if (yes) void press(action());
                                setAsking(null);
                            }}
                        />
                    </Loading>
                )}
            </Show>
        </>
    );
}

/** What moves a friendship on, for one who may connect; one who may not only takes a request back or declines one. */
const offeredFriend = (standing: ReturnType<typeof friendship>) => friendActions(standing).filter((a) => (a !== 'befriend' && a !== 'accept') || !denied('graph.connect'));

/** Where the two stand as friends, and the press (or two) that moves it on; ending a friendship is in the menu. */
function FriendControl(props: { relation: Relation; busy: boolean; size: 'mini' | 'small'; press: (a: Action) => void }): JSX.Element {
    const standing = () => friendship(props.relation);
    const waiting = () => (props.busy ? 'true' : undefined);
    return (
        <Show
            when={standing() !== 'friends'}
            fallback={
                <span class="chip" data-secondary="" data-ui="profile-friend" data-standing="friends" tabindex="-1">
                    {t('web.profile.friends')}
                </span>
            }
        >
            <For each={offeredFriend(standing())}>
                {(action, i) => (
                    <button
                        type="button"
                        class={`button ${action === 'accept' ? 'primary ' : ''}${props.size}`}
                        data-ui={i() === 0 ? 'profile-friend' : 'profile-friend-decline'}
                        data-standing={standing()}
                        data-secondary={action === 'accept' ? undefined : ''}
                        aria-disabled={waiting()}
                        onClick={() => props.press(action)}
                    >
                        {t(`web.profile.friend.${action}`)}
                    </button>
                )}
            </For>
        </Show>
    );
}
