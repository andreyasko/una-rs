/**
 * A profile's header for a signed-in member (docs/web-member-profiles.md):
 * the layout's `identity.profile` block, with what the member may do there
 * and the profile's sections under it.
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
 * - **One's own.** Edit profile opens the editor in the header's place
 *   (edit.tsx, a chunk of its own), and saved, the page is asked for again
 *   with what changed.
 * - **Sections.** Timeline, About, Content, Followers, Following and Friends
 *   are links (paths under the page, `/people/12/followers`, address.ts)
 *   with the counts in their names; the
 *   page shows the one the address names in place of the timeline
 *   (sections.tsx). A profile the viewer may not see whole (`restricted`)
 *   has none of them.
 *
 * A lazy chunk: the member's page shows stage 3's header until it comes.
 */
import { createSignal, For, lazy, Loading, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me } from '../app/api';
import { viaWorker } from '../app/realtime';
import { holdView, keepView } from '../app/views';
import { patient } from '../app/chunks';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import * as outbox from '../app/outbox';
import { problemText } from '../app/problems';
import type { Where } from '../app/router';
import { OnIntent } from '../frame/intent';
import type { MenuEntry } from '../ui/menu';
import * as api from './api';
import { pageOf, sectionAt, sectionHref, type Section } from './address';
import { after, asksFirst, friendActions, friendship, messageHref, shareUrl, type Action, type Counts, type Relation } from './logic';
import './profiles.css';
import { Wait } from '../ui/wait';

const Editor = lazy(patient(() => import('./edit').then((m) => ({ default: m.ProfileEditor }))));
const Confirm = lazy(patient(() => import('./ask').then((m) => ({ default: m.Confirm }))));
/** The report's dialog, the one items and comments ask with (social/ask.tsx). */
const Report = lazy(patient(() => import('../social/ask').then((m) => ({ default: m.Ask }))));

const Dots = () => (
    <svg viewBox="0 0 24 24" width="16" height="16" fill="currentColor" aria-hidden="true">
        <circle cx="5" cy="12" r="1.6" />
        <circle cx="12" cy="12" r="1.6" />
        <circle cx="19" cy="12" r="1.6" />
    </svg>
);

/** A section's link keeps the scroll where it is (app/router.tsx reads `noscroll`): the header stays in view. */
const KEEP_SCROLL = { noscroll: '' } as Record<string, string>;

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
};

export function ProfileHeader(props: HeaderProps): JSX.Element {
    const location = props.at;
    const [profile, setProfile] = createSignal(props.profile);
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
    const [busy, setBusy] = createSignal(false);
    const [editing, setEditing] = createSignal(false);
    const [asking, setAsking] = createSignal<Action | null>(null);
    const [reporting, setReporting] = createSignal(false);
    let root: HTMLElement | undefined;
    let gone = false;
    onCleanup(() => (gone = true));

    const id = () => profile().id;
    /** One of the account's own profiles: nothing to follow or block, and it may be edited. */
    const mine = () => props.me.profiles.some((p) => p.id === id());
    const mayEdit = () => mine() || props.me.permissions.includes('identity.profiles.edit_any');
    const mayFeature = () => props.me.permissions.includes('identity.profiles.feature');
    const relation = (): Relation | null => links()?.viewer ?? null;

    const load = () =>
        api.connections(id()).then(
            (c) => {
                if (gone) return;
                setLinks(c);
                // Kept as a view (docs/web-offline.md, "Pages from the store"): Back to this profile draws them with no request.
                if (viaWorker()) keepView('connections', id(), c);
            },
            () => {},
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
        try {
            // Kept for later (offline): drawn as made, and read again once it is sent.
            if ((await api.act(id(), action)) === api.QUEUED) return;
            if (action === 'block' || action === 'unblock') {
                // The ties as they are now, kept for the page drawn anew (its header starts from what is kept).
                await load();
                const name = profile().display_name;
                props.refresh(() => {
                    if (!root?.isConnected) focusMenu();
                    notify({ title: t(`web.profile.done.${action}`, { name }), kind: 'success' });
                });
                return;
            }
            await load();
            if (QUIET.has(action)) {
                // The friend control is drawn anew for where the two stand now: focus goes to it again.
                if (action !== 'follow' && action !== 'unfollow') queueMicrotask(() => root?.querySelector<HTMLElement>('[data-ui="profile-friend"]')?.focus());
            } else notify({ title: t(`web.profile.done.${action}`, { name: profile().display_name }), kind: 'success' });
        } catch (e) {
            if (!gone) setLinks(was);
            const words = problemText(e);
            if (words) notify({ title: words, kind: 'error' });
        } finally {
            if (!gone) setBusy(false);
        }
    };

    const focusMenu = () => queueMicrotask(() => document.querySelector<HTMLElement>('[data-ui="profile-header"] [data-ui="menu-trigger"]')?.focus());

    const share = async () => {
        const url = shareUrl(window.location.origin, profile());
        try {
            if (typeof navigator.share === 'function') {
                await navigator.share({ url, title: profile().display_name });
                return;
            }
            await navigator.clipboard.writeText(url);
            notify({ title: t('web.profile.link_copied'), kind: 'success' });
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

    const entries = (): MenuEntry[] => {
        const list: MenuEntry[] = [{ kind: 'action', value: 'share', label: t('web.profile.share') }];
        const r = relation();
        if (r && !mine()) {
            if (!r.blocking) list.push({ kind: 'action', value: r.muting ? 'unmute' : 'mute', label: t(r.muting ? 'web.profile.unmute' : 'web.profile.mute') });
            if (r.friends) list.push({ kind: 'action', value: 'unfriend', label: t('web.profile.unfriend'), destructive: true });
            list.push({ kind: 'action', value: r.blocking ? 'unblock' : 'block', label: t(r.blocking ? 'web.profile.unblock' : 'web.profile.block'), destructive: !r.blocking });
            list.push({ kind: 'action', value: 'report', label: t('web.social.report') });
        }
        if (mayFeature()) list.push({ kind: 'action', value: 'feature', label: t(profile().featured ? 'web.profile.unfeature' : 'web.profile.feature') });
        return list;
    };
    const onMenu = (value: string) => {
        if (value === 'share') void share();
        else if (value === 'feature') void feature();
        else if (value === 'report') setReporting(true);
        else void press(value as Action);
    };

    const startEdit = () => setEditing(true);
    const stopEdit = (saved: boolean) => {
        setEditing(false);
        const back = () => queueMicrotask(() => document.querySelector<HTMLElement>('[data-ui="profile-edit"]')?.focus());
        if (saved) props.refresh(back);
        else back();
    };

    const section = () => sectionAt(location.pathname, location.search)?.section ?? null;
    const count = (s: Section) => {
        const c = links();
        return c && (s === 'followers' || s === 'following' || s === 'friends') ? c[s] : null;
    };
    const nav: (Section | null)[] = [null, 'about', 'content', 'followers', 'following', 'friends'];

    return (
        <section class="block block-profile profile-page" data-kind="identity.profile" data-ui="profile-header" data-id={id()} ref={(el: HTMLElement) => (root = el)}>
            <Show
                when={!editing()}
                fallback={
                    <Loading fallback={<Wait class="profile-editing" />}>
                        <Editor profile={profile()} onClose={stopEdit} onProfile={setProfile} />
                    </Loading>
                }
            >
                <header class="profile-header" data-id={id()}>
                    <Show when={profile().cover}>
                        <img class="cover" src={`${profile().cover}?size=large`} alt="" />
                    </Show>
                    <div class="profile-head">
                        <span class="avatar-wrap" aria-hidden="true">
                            <span class="profile-face">
                                <Show when={profile().avatar} fallback={(profile().display_name.trim()[0] ?? '?').toUpperCase()}>
                                    <img src={`${profile().avatar}?size=medium`} alt="" width="96" height="96" />
                                </Show>
                            </span>
                            <Show when={!mine() && (profile() as { online?: boolean }).online}>
                                <span class="online-dot lg" />
                            </Show>
                        </span>
                        <div class="profile-names">
                            <h1>{profile().display_name}</h1>
                            <Show when={profile().handle}>
                                <p class="handle">@{profile().handle}</p>
                            </Show>
                            <p class="profile-notes">
                                <Show when={profile().featured}>
                                    <span class="chip accent" data-ui="profile-featured">
                                        {t('web.profile.featured')}
                                    </span>
                                </Show>
                                <Show when={relation()?.followed_by && !mine()}>
                                    <span class="chip" data-ui="profile-follows-you">
                                        {t('web.profile.follows_you')}
                                    </span>
                                </Show>
                            </p>
                        </div>
                    </div>
                    <Show when={profile().about}>
                        <p class="about">{profile().about}</p>
                    </Show>
                    <Show when={profile().restricted && !mine() && links() && !relation()?.blocking}>
                        <p class="muted" data-ui="profile-private">
                            {t('web.profile.private')}
                        </p>
                    </Show>
                    <Show when={relation()?.blocking}>
                        <p class="profile-blocking" role="note" data-ui="profile-blocking">
                            {t('web.profile.blocking', { name: profile().display_name })}
                        </p>
                    </Show>
                    <div class="profile-actions" role="group" aria-label={t('web.profile.actions')} data-ui="profile-actions" aria-busy={links() ? undefined : 'true'}>
                        <Show when={mayEdit()}>
                            <button type="button" class="button primary" data-ui="profile-edit" onClick={startEdit}>
                                {t('web.profile.edit')}
                            </button>
                        </Show>
                        <Show when={!mine() && relation()}>
                            {(r) => (
                                <Show
                                    when={!r().blocking}
                                    fallback={
                                        <button type="button" class="button" data-ui="profile-unblock" aria-disabled={busy() ? 'true' : undefined} onClick={() => void press('unblock')}>
                                            {t('web.profile.unblock')}
                                        </button>
                                    }
                                >
                                    <button
                                        type="button"
                                        class={`button${r().following ? '' : ' primary'}`}
                                        data-ui="profile-follow"
                                        aria-pressed={r().following ? 'true' : 'false'}
                                        aria-disabled={busy() ? 'true' : undefined}
                                        onClick={() => void press(r().following ? 'unfollow' : 'follow')}
                                    >
                                        {t(r().following ? 'web.profile.following' : 'web.profile.follow')}
                                    </button>
                                    <FriendControl relation={r()} busy={busy()} press={(a) => void press(a)} />
                                    <Show when={links()?.can_contact}>
                                        <a class="button" data-ui="profile-message" href={messageHref(id())}>
                                            {t('web.profile.message')}
                                        </a>
                                    </Show>
                                </Show>
                            )}
                        </Show>
                        <span class="profile-more">
                            {/* The menu's code (UI SDK's) comes when its button is first pointed at or pressed (frame/intent.tsx). */}
                            <OnIntent
                                load={() => import('../ui/menu')}
                                arrows
                                button={(on) => (
                                    <button type="button" class="button icon" data-ui="menu-trigger" aria-haspopup="menu" aria-expanded="false" aria-label={t('web.profile.more')} {...on}>
                                        <Dots />
                                    </button>
                                )}
                            >
                                {(mod, focus) => <mod.Menu trigger={<Dots />} label={t('web.profile.more')} triggerClass="button icon" entries={entries()} onAction={onMenu} openOnMount={focus} pendingLabel={t('web.pending')} />}
                            </OnIntent>
                        </span>
                    </div>
                </header>
                <Show when={!profile().restricted || mine()}>
                    <nav class="profile-sections" aria-label={t('web.profile.sections')} data-ui="profile-sections" data-vt-nav data-vt-indicator="none">
                        <For each={nav}>
                            {(s) => (
                                <a href={sectionHref(pageOf(location.pathname), s)} {...KEEP_SCROLL} data-section={s ?? 'timeline'} aria-current={section() === s ? 'page' : undefined}>
                                    <span>{t(`web.profile.section.${s ?? 'timeline'}`)}</span>
                                    <Show when={s && count(s) !== null}>
                                        <span class="profile-count" data-ui="profile-count">
                                            {count(s!)}
                                        </span>
                                    </Show>
                                </a>
                            )}
                        </For>
                    </nav>
                </Show>
            </Show>
            <Show when={reporting()}>
                <Loading>
                    <Report
                        kind="report"
                        what="item"
                        id={id()}
                        subject={{ type: 'profile', id: id() }}
                        opener={root?.querySelector<HTMLElement>('[data-ui="menu-trigger"]') ?? null}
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
                            opener={root?.querySelector<HTMLElement>('[data-ui="menu-trigger"]') ?? null}
                            onAnswer={(yes) => {
                                if (yes) void press(action());
                                setAsking(null);
                            }}
                        />
                    </Loading>
                )}
            </Show>
        </section>
    );
}

/** Where the two stand as friends, and the press (or two) that moves it on; ending a friendship is in the menu. */
function FriendControl(props: { relation: Relation; busy: boolean; press: (a: Action) => void }): JSX.Element {
    const standing = () => friendship(props.relation);
    const waiting = () => (props.busy ? 'true' : undefined);
    return (
        <Show
            when={standing() !== 'friends'}
            fallback={
                <span class="chip profile-friends" data-ui="profile-friend" data-standing="friends" tabindex="-1">
                    {t('web.profile.friends')}
                </span>
            }
        >
            <For each={friendActions(standing())}>
                {(action, i) => (
                    <button
                        type="button"
                        class={`button${action === 'accept' ? ' primary' : ''}`}
                        data-ui={i() === 0 ? 'profile-friend' : 'profile-friend-decline'}
                        data-standing={standing()}
                        aria-disabled={waiting()}
                        onClick={() => props.press(action)}
                    >
                        {t(`web.profile.friend.${action}`)}
                    </button>
                )}
            </For>
            <Show when={standing() === 'sent' || standing() === 'received'}>
                <span class="muted profile-sent" data-ui="profile-request">
                    {t(standing() === 'sent' ? 'web.profile.request_sent' : 'web.profile.request_received')}
                </span>
            </Show>
        </Show>
    );
}
