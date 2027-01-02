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
 * time per bar: a press meanwhile shows at once too and is sent when the first
 * is settled, the last one of its kind only (state.ts, `inTurn`). The bar says
 * `aria-busy` while it writes and stays as it looks; `aria-disabled` is for
 * what can't be pressed: offline, or a vote by one who may not react.
 *
 * Every control is one style, a bordered pill (docs/web-controls.md, "An
 * item's actions"): small on an item, mini on a comment, an icon with its
 * count, its name said to a screen reader and on hover. React and its count
 * are react-button.tsx's, whose other reactions open over the page; the
 * count opens who reacted (reactors.tsx, loaded when first pressed).
 * Buttons are toggles (`aria-pressed`).
 */
import { createEffect, createSignal, Show, lazy, Loading, onCleanup } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get } from '../app/api';
import { patient } from '../app/chunks';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import * as outbox from '../app/outbox';
import { problemText } from '../app/problems';
import { needsNetwork } from '../app/online';
import { queue, send } from '../app/send';
import { can, denied } from '../app/session';
import { CardGlyph } from '../cards/glyphs';
import { Icon } from '../frame/icon';
import { OnIntent } from '../frame/intent';
import { performed, rowEntries, rowEntry } from '../rows/entries';
import { LOCAL, shown as inState, step, type RowAction } from '../rows/logic';
import type { MenuEntry } from '../ui/menu';
import * as api from './api';
import { onItems, tell } from './bus';
import { ReactButton } from './react-button';
import { caughtUp, favorite, inTurn, react, repost, settled, vote, type Copy, type Press, type Social } from './state';
import './social.css';

/** What a write the outbox kept for later answers `write`: nothing to read back yet. */
const QUEUED = Symbol('queued');

const Ask = lazy(patient(() => import('./ask').then((m) => ({ default: m.Ask }))));
const Reactors = lazy(patient(() => import('./reactors').then((m) => ({ default: m.Reactors }))));

const pressed = (on: boolean) => (on ? 'true' : 'false');

/** What a bar or a capsule shows and its writes: `press` makes one in its turn (state.ts), `ahead` shows the ones still waiting. */
function createWrites(first: Social) {
    const [stored, setStored] = createSignal(first);
    const [waiting, setWaiting] = createSignal<Press<Social>[]>([]);
    const [busy, setBusy] = createSignal(false);
    // Kept beside the signal: one just written is read back as it was until the change settles.
    let held = first;
    const state = { get: () => held, set: (s: Social) => void setStored((held = s)) };
    const press = inTurn<Social>(state, {
        waiting: setWaiting,
        busy: setBusy,
        refused: (e) => {
            const words = problemText(e);
            if (words) notify({ title: words, kind: 'error' });
        },
    });
    return { state, stored, busy, press, ahead: (s: Social) => waiting().reduce((now, p) => p.next(now), s) };
}

/** Tells the bus the viewer's vote as it now stands: the lists that show the item's score follow it. */
const tellVote = (item: string) => (now: Social) => tell({ type: 'voted', item, score: now.score, vote: now.vote as 1 | -1 | null });

export function ScoreView(props: {
    score: number | null;
    vote: number | null | undefined;
    /** Why the viewer can't press this vote now, in words; undefined when they can. */
    why?: (value: 1 | -1) => string | undefined;
    busy?: boolean;
    size?: 'compact' | 'regular';
    onVote?: (value: 1 | -1) => void;
}): JSX.Element {
    const size = () => (props.size === 'compact' ? 'mini' : 'small');
    return (
        <span class="button-group pill bordered score-capsule" data-ui="score-capsule" data-vote={props.vote ?? 0} role="group" aria-label={t('web.social.votes')}>
            <button
                type="button"
                class={`button ghost icon ${size()} score-btn`}
                data-ui="vote-up"
                aria-pressed={pressed(props.vote === 1)}
                aria-disabled={props.why?.(1) ? 'true' : undefined}
                aria-busy={props.busy ? 'true' : undefined}
                title={props.why?.(1)}
                aria-label={t('web.social.vote.up')}
                onClick={() => props.onVote?.(1)}
            >
                <CardGlyph name="up" size={16} />
            </button>
            <Show when={props.score !== null}>
                <span class="social-count score-value" data-ui="score">
                    <span class="visually-hidden">{t('web.social.score')} </span>
                    {props.score}
                </span>
            </Show>
            <button
                type="button"
                class={`button ghost icon ${size()} score-btn`}
                data-ui="vote-down"
                aria-pressed={pressed(props.vote === -1)}
                aria-disabled={props.why?.(-1) ? 'true' : undefined}
                aria-busy={props.busy ? 'true' : undefined}
                title={props.why?.(-1)}
                aria-label={t('web.social.vote.down')}
                onClick={() => props.onVote?.(-1)}
            >
                <CardGlyph name="down" size={16} />
            </button>
        </span>
    );
}

/** Why the viewer can't vote now, in words; undefined when they can. Taking their own vote back is always theirs. */
const noVote = (may: boolean, own: boolean) => (may || own ? needsNetwork() : t('problem.permission_denied'));

/** An item's votes on their own, for a row of a list (blocks/discussion_list.tsx). */
export function ScoreCapsule(props: {
    id: string;
    score: number | null | undefined;
    vote: number | null | undefined;
    /** Voting takes the same permission as reacting; unknown is taken as yes, and una-rs says if not. */
    canReact?: boolean;
}): JSX.Element {
    const now = () => ({ score: props.score ?? 0, vote: props.vote ?? null });
    const writes = createWrites({ comments: 0, reactions: 0, counts: null, reposts: 0, reaction: null, favorited: false, reposted: false, ...now() });
    const shown = () => writes.ahead(writes.stored());
    // The list's copy changed (a vote on the item's page, the list read again): followed, unless a press is on its way.
    createEffect(
        now,
        (came) => {
            if (!writes.busy()) writes.state.set({ ...writes.state.get(), ...came });
        },
        { defer: true },
    );
    const why = (value: 1 | -1) => noVote(props.canReact !== false && !denied('social.react'), shown().vote === value);
    const cast = (value: 1 | -1) => {
        const words = why(value);
        if (words) return notify({ title: words });
        const next = shown().vote === value ? null : value;
        void writes.press({ what: 'vote', next: (s) => vote(s, next), write: async () => void (await api.setVote(props.id, next)), done: tellVote(props.id) });
    };
    return <ScoreView score={shown().score} vote={shown().vote} size="compact" busy={writes.busy()} why={why} onVote={cast} />;
}

export type BarProps = {
    /** The content's id: an item's or a comment's. */
    id: string;
    /** A comment and a thread's message are read among others, and take the small bar. */
    what: 'item' | 'comment' | 'message';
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
    children?: JSX.Element;
};

export function ItemBar(props: BarProps): JSX.Element {
    const writes = createWrites({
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
    const { state, stored, busy } = writes;
    // A reaction the member made that the server doesn't have yet (the outbox's: offline, before a reload, in another
    // tab) is counted as made, whatever the page's copy says meanwhile; refused, it isn't. A press still waiting for
    // its turn is newer than either.
    const reactionPath = `/content/${encodeURIComponent(props.id)}/reaction`;
    const social = (): Social => {
        const mine = outbox.entries().filter((e) => e.kind === 'reaction' && e.path === reactionPath && e.state !== 'refused' && e.state !== 'void');
        const last = mine[mine.length - 1];
        return writes.ahead(last ? react(stored(), last.method === 'DELETE' ? null : ((last.body as { kind?: string } | null)?.kind ?? null)) : stored());
    };
    // Null until `GET /reactions` answers: a press gives the default meanwhile. A failure is asked for again when the
    // viewer next reaches for React (react-button.tsx).
    const [kinds, setKinds] = createSignal<string[] | null>(null);
    const askKinds = () => api.reactionKinds().then((k) => (gone || setKinds(k), k));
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

    // The page's copy of the item changed (the change stream answered it anew: someone else reacted, voted, commented or
    // reposted): the bar follows what changed in it, unless a press of its own is on its way, whose answer settles it.
    let had: Copy | null = null;
    createEffect(
        (): Copy => ({
            comments: props.stats?.comments,
            reactions: props.stats?.reactions,
            reposts: props.stats?.reposts,
            score: props.stats?.score,
            reaction: props.viewer.reaction ?? null,
            vote: props.viewer.vote ?? null,
            favorited: props.viewer.favorited,
            reposted: props.activity?.reposted,
        }),
        (now) => {
            const was = had;
            had = now;
            if (was && !busy()) state.set(caughtUp(state.get(), was, now));
        },
    );

    // The item's thread counted its comments again (one written or deleted, here or by someone else): the page's copy
    // of the item may not hear of it, so the bar follows the thread.
    if (props.what === 'item') {
        onCleanup(
            onItems((e) => {
                if (e.type !== 'counted' || e.item !== props.id || e.comments === state.get().comments) return;
                state.set({ ...state.get(), comments: e.comments });
            }),
        );
    }

    void askKinds().catch(() => {});

    /** One write, shown at once; then the server's counts. */
    const write = (what: string, next: (now: Social) => Social, call: () => Promise<unknown>, done?: (now: Social) => void) =>
        writes.press({
            what,
            next,
            done,
            write: async () => {
                // Kept for later (offline): shown as made, and the stream says the counts once it is sent.
                if ((await call()) === QUEUED) return;
                const now = await api.summary(props.id).catch(() => null);
                return now ? (shown: Social) => settled(shown, now) : undefined;
            },
        });

    const setReaction = (kind: string | null) =>
        write(
            'reaction',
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
    /** As the item said, and still: reactions switched off for the site leave an open page too. */
    const mayReact = () => props.viewer.can_react && !denied('social.react');
    const whyNoVote = (value: 1 | -1) => noVote(mayReact(), social().vote === value);
    const setVote = (value: 1 | -1) => {
        const words = whyNoVote(value);
        if (words) return notify({ title: words });
        const next = social().vote === value ? null : value;
        void write('vote', (s) => vote(s, next), () => api.setVote(props.id, next), tellVote(props.id));
    };
    const toggleFavorite = () => {
        const on = !social().favorited;
        return write('favorite', (s) => favorite(s, on), () => api.setFavorite(props.id, on));
    };
    const toggleRepost = () => {
        const activity = props.activity;
        if (!activity) return;
        const on = !social().reposted;
        return write(
            'repost',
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
        if (!props.own && can('social.report')) list.push({ kind: 'action', value: 'report', label: t('web.social.report') });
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
    const size = () => (props.what === 'item' ? 'small' : 'mini');
    const repostWords = () => [social().reposted ? t('web.social.reposted') : t('web.social.repost'), social().reposts > 0 ? t('web.social.reposts', { count: social().reposts }) : ''].filter(Boolean).join(', ');
    // Votes, reposts and saves need the network (only reactions wait in the outbox): disabled offline, with why.
    const offline = () => (needsNetwork() ? 'true' : undefined);
    const writing = () => (busy() ? 'true' : undefined);
    const whenOnline = (run: () => unknown) => () => {
        const why = needsNetwork();
        if (why) notify({ title: why });
        else void run();
    };

    return (
        <div class="social-bar" role="group" aria-label={t('web.social.actions')} data-ui="item-bar" data-id={props.id} ref={(el: HTMLDivElement) => (bar = el)}>
            {/* One's own reaction is taken back also where no new one may be given: the button stays for it, with no others to choose.
                Others' stay counted there, and who gave them is still said. */}
            <Show when={mayReact() || social().reaction !== null || social().reactions > 0}>
                <ReactButton
                    size={size()}
                    closed={!mayReact()}
                    kinds={mayReact() ? kinds() : []}
                    ask={askKinds}
                    given={social().reaction}
                    count={social().reactions}
                    busy={busy()}
                    listing={listing()}
                    onReact={(kind) => void setReaction(kind)}
                    onList={() => setListing(true)}
                />
            </Show>
            <Show when={props.votes}>
                <ScoreView size={props.what === 'item' ? 'regular' : 'compact'} score={social().score} vote={social().vote} busy={busy()} why={whyNoVote} onVote={setVote} />
            </Show>
            <Show when={props.commentsHref}>
                <a class={`button bordered pill ${size()}`} data-ui="comments-link" href={props.commentsHref} aria-label={t('web.social.comments', { count: social().comments })} title={t('web.social.comments', { count: social().comments })}>
                    <Icon name="message-circle" />
                    <Show when={social().comments > 0}>
                        <span class="social-count" aria-hidden="true">
                            {social().comments}
                        </span>
                    </Show>
                </a>
            </Show>
            {props.children}
            <Show when={props.activity && (props.activity.can_repost || social().reposted)}>
                <button type="button" class={`button bordered pill ${size()}`} data-ui="repost" aria-label={repostWords()} aria-pressed={pressed(social().reposted)} aria-disabled={offline()} aria-busy={writing()} title={needsNetwork() ?? repostWords()} onClick={whenOnline(toggleRepost)}>
                    <Icon name="repeat-2" />
                    <Show when={social().reposts > 0}>
                        <span class="social-count" data-ui="repost-count" aria-hidden="true">
                            {social().reposts}
                        </span>
                    </Show>
                </button>
            </Show>
            <Show when={props.favorites || entries().length}>
                <span class="social-end">
                    <Show when={props.favorites}>
                        <button
                            type="button"
                            class={`button bordered pill icon ${size()}`}
                            data-ui="favorite"
                            aria-label={t('web.social.save')}
                            aria-pressed={pressed(social().favorited)}
                            aria-disabled={offline()}
                            aria-busy={writing()}
                            title={needsNetwork() ?? (social().favorited ? t('web.social.saved') : t('web.social.save'))}
                            onClick={whenOnline(toggleFavorite)}
                        >
                            <Icon name="bookmark" />
                        </button>
                    </Show>
                    <Show when={entries().length}>
                        {/* The menu's code (UI SDK's) comes when its button is first pointed at or pressed (frame/intent.tsx). */}
                        <OnIntent
                            load={() => import('../ui/menu')}
                            arrows
                            button={(on) => (
                                <button type="button" class={`button bordered pill icon ${size()}`} data-ui="menu-trigger" aria-haspopup="menu" aria-expanded="false" aria-label={t('web.social.more')} {...on}>
                                    <Icon name="ellipsis" />
                                </button>
                            )}
                        >
                            {(mod, focus) => <mod.Menu trigger={<Icon name="ellipsis" />} label={t('web.social.more')} triggerClass={`button bordered pill icon ${size()}`} entries={entries()} onAction={act} openOnMount={focus} pendingLabel={t('web.pending')} />}
                        </OnIntent>
                    </Show>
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
