/**
 * The bar under an item or a comment: react, vote, repost, save, and a menu.
 * What the viewer may do is the API's word (`viewer.can_react`, `can_edit`,
 * `can_delete`, `can_repost`); every write is still checked there. An item's
 * menu is what una-rs offers the viewer on it (`actions`: `feed_row` on a
 * card, its kind's row menu on its page, which Studio edits), worded as it
 * words them, Delete last; a comment's is Edit, Delete and Report by its
 * `viewer`.
 *
 * A press shows at once and is taken back with a toast if una-rs refuses
 * (state.ts, `attempt`); the counts are then the server's
 * (`GET /content/{id}/social`), as the writes answer nothing. One write at a
 * time per bar: a second press waits for the first.
 *
 * The reaction button gives the site's first kind, or takes the viewer's
 * away; the button beside it opens the other kinds, a group of buttons in
 * the page (no hover, so touch and keyboard reach it the same way; Escape
 * closes it and focus returns). Buttons are toggles (`aria-pressed`), with
 * their counts in their names. The reaction count is a button of its own
 * that opens who reacted (reactors.tsx, loaded when first pressed).
 */
import { createEffect, createSignal, For, Show, lazy, Loading, onCleanup } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get } from '../app/api';
import { patient } from '../app/chunks';
import { has, t } from '../app/i18n';
import { notify } from '../app/notify';
import * as outbox from '../app/outbox';
import { problemText } from '../app/problems';
import { needsNetwork } from '../app/online';
import { queue, send } from '../app/send';
import { OnIntent } from '../frame/intent';
import { performed, rowEntries, rowEntry } from '../rows/entries';
import { LOCAL, shown as inState, step, type RowAction } from '../rows/logic';
import type { MenuEntry } from '../ui/menu';
import * as api from './api';
import { onItems, tell } from './bus';
import { attempt, favorite, react, repost, settled, vote, type Social } from './state';
import './social.css';

/** What a write the outbox kept for later answers `write`: nothing to read back yet. */
const QUEUED = Symbol('queued');

const Ask = lazy(patient(() => import('./ask').then((m) => ({ default: m.Ask }))));
const Reactors = lazy(patient(() => import('./reactors').then((m) => ({ default: m.Reactors }))));

const GLYPHS: Record<string, string> = { like: '👍', love: '❤️', laugh: '😄', wow: '😮', sad: '😢', angry: '😠' };
export const glyph = (kind: string) => (Object.hasOwn(GLYPHS, kind) ? GLYPHS[kind]! : '★');
export const kindName = (kind: string) => (has(`reaction.${kind}`) ? t(`reaction.${kind}`) : kind);

const Dots = () => (
    <svg viewBox="0 0 24 24" width="16" height="16" fill="currentColor" aria-hidden="true">
        <circle cx="5" cy="12" r="1.6" />
        <circle cx="12" cy="12" r="1.6" />
        <circle cx="19" cy="12" r="1.6" />
    </svg>
);

const UP_PATH =
    'M9 19a1 1 0 0 0 1 1h4a1 1 0 0 0 1-1v-6a1 1 0 0 1 1-1h3.293a.707.707 0 0 0 .5-1.207l-7.086-7.086a1 1 0 0 0-1.414 0l-7.086 7.086a.707.707 0 0 0 .5 1.207H8a1 1 0 0 1 1 1z';
const DOWN_PATH =
    'M9 5a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v6a1 1 0 0 0 1 1h3.293a.707.707 0 0 1 .5 1.207l-7.086 7.086a1 1 0 0 1-1.414 0l-7.086-7.086a.707.707 0 0 1 .5-1.207H8a1 1 0 0 0 1-1z';

const pressed = (on: boolean) => (on ? 'true' : 'false');

export function ScoreView(props: {
    score: number | null;
    vote: number | null | undefined;
    disabled?: boolean;
    title?: string;
    size?: 'compact' | 'regular';
    /** A row's votes: no fill, a 1px edge, as the replies button beside them. */
    bordered?: boolean;
    onVote?: (value: 1 | -1) => void;
}): JSX.Element {
    const btnSize = () => (props.size === 'compact' ? 'mini' : 'small');
    const up = () => props.vote === 1;
    const down = () => props.vote === -1;
    return (
        <span
            class={`button-group pill${props.bordered ? ' bordered' : ''} social-votes score-capsule${props.size === 'compact' ? ' compact' : ''}`}
            data-ui="score-capsule"
            data-vote={props.vote ?? 0}
            role="group"
            aria-label={t('web.social.votes')}
        >
            <button
                type="button"
                class={`button ghost icon ${btnSize()} score-btn`}
                data-ui="vote-up"
                aria-pressed={pressed(up())}
                aria-disabled={props.disabled ? 'true' : undefined}
                title={props.title}
                aria-label={t('web.social.vote.up')}
                onClick={() => props.onVote?.(1)}
            >
                <svg viewBox="0 0 24 24" width="16" height="16" fill={up() ? 'currentColor' : 'none'} stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                    <path d={UP_PATH} />
                </svg>
            </button>
            <Show when={props.score !== null}>
                <span class="social-count score-value" data-ui="score">
                    <span class="visually-hidden">{t('web.social.score')} </span>
                    {props.score}
                </span>
            </Show>
            <button
                type="button"
                class={`button ghost icon ${btnSize()} score-btn`}
                data-ui="vote-down"
                aria-pressed={pressed(down())}
                aria-disabled={props.disabled ? 'true' : undefined}
                title={props.title}
                aria-label={t('web.social.vote.down')}
                onClick={() => props.onVote?.(-1)}
            >
                <svg viewBox="0 0 24 24" width="16" height="16" fill={down() ? 'currentColor' : 'none'} stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                    <path d={DOWN_PATH} />
                </svg>
            </button>
        </span>
    );
}

/** Standalone flat bx_score capsule for cards & compact discussion rows. */
export function ScoreCapsule(props: {
    id: string;
    score: number | null | undefined;
    vote: number | null | undefined;
    canReact?: boolean;
    size?: 'compact' | 'regular';
    bordered?: boolean;
    onChanged?: (score: number | null, currentVote: 1 | -1 | null) => void;
}): JSX.Element {
    const [stored, setStored] = createSignal<Social>({
        comments: 0,
        reactions: 0,
        counts: null,
        reposts: 0,
        score: props.score ?? 0,
        reaction: null,
        vote: (props.vote as 1 | -1 | null | undefined) ?? null,
        favorited: false,
        reposted: false,
    });
    const state = { get: stored, set: setStored };
    const [busy, setBusy] = createSignal(false);
    const cast = async (value: 1 | -1) => {
        const why = needsNetwork();
        if (why) {
            notify({ title: why });
            return;
        }
        if (busy() || props.canReact === false) return;
        const next = stored().vote === value ? null : value;
        setBusy(true);
        try {
            await attempt(state, (s) => vote(s, next), () => api.setVote(props.id, next));
            props.onChanged?.(stored().score, stored().vote as 1 | -1 | null);
        } catch (e) {
            notify({ title: problemText(e), kind: 'error' });
        } finally {
            setBusy(false);
        }
    };
    return (
        <ScoreView
            score={stored().score}
            vote={stored().vote}
            size={props.size ?? 'compact'}
            bordered={props.bordered}
            disabled={busy() || !!needsNetwork() || props.canReact === false}
            title={needsNetwork()}
            onVote={(v) => void cast(v)}
        />
    );
}

export type BarProps = {
    /** The content's id: an item's or a comment's. */
    id: string;
    what: 'item' | 'comment';
    viewer: api.ItemViewer;
    /** The counts the page came with; a comment comes with none. */
    stats?: { comments?: number; reactions?: number; reposts?: number; score?: number | null };
    /** The activity that shows the item, for reposting. */
    activity?: { id: string; reposted: boolean; can_repost: boolean } | null;
    votes?: boolean;
    favorites?: boolean;
    /** The viewer's own: not reported. */
    own?: boolean;
    /** Where the comments are, for the count's link. */
    commentsHref?: string;
    onEdit?: () => void;
    /**
     * What una-rs offers the viewer in the item's menu, in its order; none for a comment, whose menu is Edit, Delete
     * and Report by `viewer`. Edit and Delete are left out where `onEdit` or `remove` is.
     */
    actions?: RowAction[];
    /** The item's name, for what a write from its menu says. */
    name?: string;
    /** The delete, when this app knows how; asked for after the question. */
    remove?: () => Promise<unknown>;
    onRemoved?: () => void;
    /** Hears the counts as they change (an item's card shows some of its own). */
    onSocial?: (social: Social) => void;
    children?: JSX.Element;
};

export function ItemBar(props: BarProps): JSX.Element {
    const [stored, setSocial] = createSignal<Social>({
        comments: props.stats?.comments ?? 0,
        reactions: props.stats?.reactions ?? 0,
        counts: null,
        reposts: props.stats?.reposts ?? 0,
        score: props.stats?.score ?? null,
        reaction: props.viewer.reaction ?? null,
        vote: props.viewer.vote ?? null,
        favorited: props.viewer.favorited,
        reposted: props.activity?.reposted ?? false,
    });
    // A reaction the member made that the server doesn't have yet (the outbox's: offline, before a reload, in another
    // tab) is counted as made, whatever the page's copy says meanwhile; refused, it isn't.
    const reactionPath = `/content/${encodeURIComponent(props.id)}/reaction`;
    const social = (): Social => {
        const mine = outbox.entries().filter((e) => e.kind === 'reaction' && e.path === reactionPath && e.state !== 'refused' && e.state !== 'void');
        const last = mine[mine.length - 1];
        if (!last) return stored();
        return react(stored(), last.method === 'DELETE' ? null : ((last.body as { kind?: string } | null)?.kind ?? null));
    };
    const [busy, setBusy] = createSignal(false);
    // Null until `GET /reactions` answers: the choice of kind is drawn meanwhile, so the bar doesn't move when it does.
    const [kinds, setKinds] = createSignal<string[] | null>(null);
    const [picking, setPicking] = createSignal(false);
    const [asking, setAsking] = createSignal<'delete' | 'report' | null>(null);
    const [listing, setListing] = createSignal(false);
    // The menu as una-rs offered it, and as a write from it left it until una-rs answers the item anew.
    const [offered, setOffered] = createSignal<RowAction[] | undefined>(props.actions);
    createEffect(
        () => props.actions,
        (now) => void setOffered(now),
    );
    let bar: HTMLDivElement | undefined;
    let gone = false;
    onCleanup(() => (gone = true));

    // The page's copy of the item changed (the change stream answered it anew: someone else reacted, commented or
    // reposted): the bar follows it, unless a press of its own is on its way, whose answer settles it.
    type Came = { comments?: number; reactions?: number; reposts?: number; reaction: string | null; favorited: boolean; reposted?: boolean };
    let came = '';
    createEffect(
        (): Came => ({
            comments: props.stats?.comments,
            reactions: props.stats?.reactions,
            reposts: props.stats?.reposts,
            reaction: props.viewer.reaction ?? null,
            favorited: props.viewer.favorited,
            reposted: props.activity?.reposted,
        }),
        (now) => {
            const key = JSON.stringify(now);
            const first = came === '';
            if (key === came) return;
            came = key;
            if (first || busy()) return;
            setSocial((s) => ({
                ...s,
                comments: now.comments ?? s.comments,
                reactions: now.reactions ?? s.reactions,
                // By kind is only what the server said for the old total.
                counts: now.reactions === undefined || now.reactions === s.reactions ? s.counts : null,
                reposts: now.reposts ?? s.reposts,
                reaction: now.reaction,
                favorited: now.favorited,
                reposted: now.reposted ?? s.reposted,
            }));
        },
    );

    // The item's thread counted its comments again (one written or deleted, here or by someone else): the page's copy
    // of the item may not hear of it, so the bar follows the thread.
    if (props.what === 'item') {
        onCleanup(
            onItems((e) => {
                if (e.type !== 'counted' || e.item !== props.id || e.comments === stored().comments) return;
                state.set({ ...stored(), comments: e.comments });
            }),
        );
    }

    void api.reactionKinds().then(
        (k) => gone || setKinds(k),
        () => {},
    );
    // Votes aren't in what a page carries: asked for where they are shown.
    if (props.votes) void api.summary(props.id).then((s) => gone || setSocial((now) => settled(now, s)), () => {});

    const state = { get: stored, set: (s: Social) => (setSocial(s), props.onSocial?.(s)) };
    /** One write, shown at once; then the server's counts. */
    const write = async (next: (now: Social) => Social, call: () => Promise<unknown>) => {
        if (busy()) return;
        setBusy(true);
        try {
            await attempt(state, next, async () => {
                // Kept for later (offline): shown as made, and the stream says the counts once it is sent.
                if ((await call()) === QUEUED) return;
                const now = await api.summary(props.id).catch(() => null);
                return now ? (shown: Social) => settled(shown, now) : undefined;
            });
        } catch (e) {
            const words = problemText(e);
            if (words) notify({ title: words, kind: 'error' });
        } finally {
            setBusy(false);
        }
    };

    const first = () => kinds()?.[0] ?? 'like';
    const setReaction = (kind: string | null) =>
        write(
            (s) => react(s, kind),
            async () => {
                const q = await queue(kind === null ? 'DELETE' : 'PUT', reactionPath, kind === null ? undefined : { kind });
                try {
                    return 'queued' in (await q.first) ? QUEUED : undefined;
                } catch (e) {
                    outbox.dismiss(q.key);
                    throw e;
                }
            },
        );
    const pick = (kind: string) => {
        closePicker();
        void setReaction(social().reaction === kind ? null : kind);
    };
    const openPicker = () => {
        setPicking(true);
        queueMicrotask(() => bar?.querySelector<HTMLElement>(`[data-ui="react-kinds"] [aria-pressed="true"], [data-ui="react-kinds"] button`)?.focus());
    };
    const closePicker = () => {
        if (!picking()) return;
        setPicking(false);
        bar?.querySelector<HTMLElement>('[data-ui="react-more"]')?.focus();
    };

    const setVote = (value: number) => {
        const next = social().vote === value ? null : value;
        return write((s) => vote(s, next), () => api.setVote(props.id, next));
    };
    const toggleFavorite = () => {
        const on = !social().favorited;
        return write((s) => favorite(s, on), () => api.setFavorite(props.id, on));
    };
    const toggleRepost = () => {
        const activity = props.activity;
        if (!activity) return;
        const on = !social().reposted;
        return write(
            (s) => repost(s, on),
            // The repost's own activity is what undoing it names; una-rs answers the one there is when asked again.
            async () => {
                const mine = await api.repost(activity.id);
                if (!on) await api.unrepost(mine.id);
            },
        );
    };

    const entries = (): MenuEntry[] => {
        const actions = offered();
        if (actions) {
            // Edit and Delete where this app knows how; Save is the bar's own button, not repeated in its menu.
            const may = (a: RowAction) => (a.action !== 'social.edit' || !!props.onEdit) && (a.action !== 'social.delete' || !!props.remove) && (a.action !== 'social.favorite' || !props.favorites);
            // The client's own actions keep the values a comment's menu has.
            const entry = (a: RowAction) => rowEntry(a, LOCAL.includes(a.action) ? a.action.slice('social.'.length) : a.action);
            return rowEntries([], performed(actions, props.id).filter(may), entry);
        }
        const list: MenuEntry[] = [];
        if (props.onEdit && props.viewer.can_edit) list.push({ kind: 'action', value: 'edit', label: t('web.social.edit') });
        if (props.remove && props.viewer.can_delete) list.push({ kind: 'action', value: 'delete', label: t('web.social.delete'), destructive: true });
        if (!props.own) list.push({ kind: 'action', value: 'report', label: t('web.social.report') });
        return list;
    };
    /**
     * One of una-rs's actions with a write of its own (rows/logic.ts): the menu says it is pending until una-rs
     * answers, and then where it stands. Its own write, so a reaction on its way doesn't hold it up. On a card, the
     * activity is read anew and every open list told, so a card drawn again from the store says the same.
     */
    const press = async (value: string) => {
        const a = offered()?.find((x) => x.action === value);
        const s = a && step(a.action, a.state, props.id);
        if (!a || !s) return;
        try {
            const after = s.settle(await send<unknown>(s.method, s.path, s.body));
            setOffered((all) => all && (after === null || after === 'gone' ? all.filter((x) => x.action !== value) : all.map((x) => (x.action === value ? inState(x, after) : x))));
            notify({ title: t('web.rows.done', { name: props.name ?? '' }), kind: 'success' });
            const activity = props.activity?.id;
            // Done either way: a read that fails leaves the store until the stream says.
            const now = activity && (await get<api.Activity>(`/activities/${encodeURIComponent(activity)}`).catch(() => null));
            if (now) tell({ type: 'changed', activity: now });
        } catch (e) {
            notify({ title: problemText(e), kind: 'error' });
        }
    };
    const act = (value: string) => {
        // Editing, deleting and reporting need the network: said, not started.
        const why = needsNetwork();
        if (why) return notify({ title: why });
        if (value === 'edit') props.onEdit?.();
        else if (value === 'delete' || value === 'report') setAsking(value);
        else return press(value);
    };
    const waiting = () => (busy() ? 'true' : undefined);
    // Votes, reposts and saves need the network (only reactions wait in the outbox): disabled offline, with why.
    const online = () => (busy() || needsNetwork() ? 'true' : undefined);
    const whenOnline = (run: () => unknown) => () => {
        const why = needsNetwork();
        if (why) notify({ title: why });
        else void run();
    };

    return (
        <div class="social-bar" role="group" aria-label={t('web.social.actions')} data-ui="item-bar" data-id={props.id} ref={(el: HTMLDivElement) => (bar = el)}>
            <Show when={props.viewer.can_react}>
                <span class="social-react">
                    <button
                        type="button"
                        class="button ghost small"
                        data-ui="react"
                        data-kind={social().reaction ?? ''}
                        aria-pressed={pressed(social().reaction !== null)}
                        aria-disabled={waiting()}
                        onClick={() => void setReaction(social().reaction === null ? first() : null)}
                    >
                        <span aria-hidden="true">{glyph(social().reaction ?? first())}</span>
                        <span>{kindName(social().reaction ?? first())}</span>
                    </button>
                    <Show when={(kinds()?.length ?? 2) > 1}>
                        <button
                            type="button"
                            class="button ghost icon small"
                            data-ui="react-more"
                            aria-label={t('web.social.react.choose')}
                            aria-expanded={pressed(picking())}
                            onClick={() => (picking() ? closePicker() : openPicker())}
                        >
                            <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                                <path d="m6 9 6 6 6-6" />
                            </svg>
                        </button>
                    </Show>
                    <Show when={picking()}>
                        <span
                            class="social-kinds"
                            role="group"
                            aria-label={t('web.social.react.choose')}
                            data-ui="react-kinds"
                            onKeyDown={(e) => {
                                if (e.key === 'Escape') {
                                    e.stopPropagation();
                                    closePicker();
                                }
                            }}
                        >
                            <For each={kinds() ?? []}>
                                {(kind) => (
                                    <button type="button" class="button ghost icon small" data-kind={kind} aria-pressed={pressed(social().reaction === kind)} aria-label={kindName(kind)} title={kindName(kind)} onClick={() => pick(kind)}>
                                        <span aria-hidden="true">{glyph(kind)}</span>
                                    </button>
                                )}
                            </For>
                        </span>
                    </Show>
                </span>
            </Show>
            <Show when={social().reactions > 0}>
                <button
                    type="button"
                    class="button ghost small"
                    data-ui="reactors-open"
                    aria-haspopup="dialog"
                    aria-label={t('web.reactors.open', { count: social().reactions })}
                    aria-expanded={pressed(listing())}
                    onClick={() => setListing(true)}
                >
                    <span class="social-count" data-ui="react-count" aria-hidden="true">
                        {social().reactions}
                    </span>
                </button>
            </Show>
            <Show when={props.votes}>
                <ScoreView
                    score={social().score}
                    vote={social().vote}
                    disabled={!!online()}
                    title={needsNetwork()}
                    onVote={(v) => {
                        const why = needsNetwork();
                        if (why) notify({ title: why });
                        else void setVote(v);
                    }}
                />
            </Show>
            <Show when={props.commentsHref}>
                <a class="button ghost small" data-ui="comments-link" href={props.commentsHref}>
                    {t('web.social.comments', { count: social().comments })}
                </a>
            </Show>
            {props.children}
            <Show when={props.activity && (props.activity.can_repost || social().reposted)}>
                <button type="button" class="button ghost small" data-ui="repost" aria-pressed={pressed(social().reposted)} aria-disabled={online()} title={needsNetwork()} onClick={whenOnline(toggleRepost)}>
                    <span>{social().reposted ? t('web.social.reposted') : t('web.social.repost')}</span>
                    <Show when={social().reposts > 0}>
                        <span class="social-count" data-ui="repost-count" aria-hidden="true">
                            {social().reposts}
                        </span>
                        <span class="visually-hidden">{t('web.social.reposts', { count: social().reposts })}</span>
                    </Show>
                </button>
            </Show>
            <Show when={props.favorites}>
                <button type="button" class="button ghost small" data-ui="favorite" aria-pressed={pressed(social().favorited)} aria-disabled={online()} title={needsNetwork()} onClick={whenOnline(toggleFavorite)}>
                    {social().favorited ? t('web.social.saved') : t('web.social.save')}
                </button>
            </Show>
            <Show when={entries().length}>
                <span class="social-more">
                    {/* The menu's code (UI SDK's) comes when its button is first pointed at or pressed (frame/intent.tsx). */}
                    <OnIntent
                        load={() => import('../ui/menu')}
                        arrows
                        button={(on) => (
                            <button type="button" class="button ghost icon small" data-ui="menu-trigger" aria-haspopup="menu" aria-expanded="false" aria-label={t('web.social.more')} {...on}>
                                <Dots />
                            </button>
                        )}
                    >
                        {(mod, focus) => <mod.Menu trigger={<Dots />} label={t('web.social.more')} triggerClass="button ghost icon small" entries={entries()} onAction={act} openOnMount={focus} pendingLabel={t('web.pending')} />}
                    </OnIntent>
                </span>
            </Show>
            <Show when={listing()}>
                <Loading>
                    <Reactors
                        id={props.id}
                        total={social().reactions}
                        counts={social().counts}
                        kinds={kinds() ?? []}
                        opener={bar?.querySelector<HTMLElement>('[data-ui="reactors-open"]') ?? null}
                        onClosed={() => setListing(false)}
                    />
                </Loading>
            </Show>
            <Show when={asking()}>
                {(kind) => (
                    <Loading>
                        <Ask
                            kind={kind()}
                            what={props.what}
                            id={props.id}
                            remove={props.remove}
                            opener={bar?.querySelector<HTMLElement>('[data-ui="menu-trigger"]') ?? null}
                            onClosed={() => setAsking(null)}
                            onRemoved={props.onRemoved}
                        />
                    </Loading>
                )}
            </Show>
        </div>
    );
}
