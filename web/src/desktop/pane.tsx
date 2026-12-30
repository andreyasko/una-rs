/**
 * The detail pane (docs/desktop.md, "Panes"): in a wide window, an item followed from a feed or from the
 * notifications opens beside the list rather than in its place, and the list stays where the reader left it. The
 * messenger has had its own two panes since stage 4h (messages/messenger.tsx); this is the same for the rest.
 *
 * - **Where.** A window at least `WIDE` wide, in the app and in a browser alike: a feed card's links to its item
 *   (its time, title, picture, comments) and a notification's link to what it is about, inside the page's main
 *   column. Not on an item's own page, in the messenger, or in an item's own window.
 * - **The address** keeps the list's and names the item in `?pane=`, replaced in place: opening one, or another,
 *   makes no history entry, so Back leaves the list as it would have, and a reload or Back to the list opens the
 *   pane again. A window narrower than `WIDE` with a pane in its address shows the item's own page instead.
 * - **The item** is what the feed held of it at once, and the item's page from una-rs (`/layout/resolve`) once it
 *   answers: its view and its comments, the member app's own components.
 * - **The motion** is a view transition (app/transition.ts): the card or row the reader followed grows into the
 *   pane, the list stays still, and closing shrinks the item back into its card.
 * - **Closing**: the pane's button, Escape (the command table's `view.close_pane`), or following a link elsewhere.
 *   Focus goes into the pane as it opens, and back to the link it was opened from as it closes.
 *
 * A lazy chunk of its own, loaded with the desktop layer (desktop/boot.ts) after the first paint, for members.
 */
import { createEffect, createMemo, createSignal, onCleanup, Show, untrack } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type ResolvedPage } from '../app/api';
import { pause } from '../app/boot';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { navigate, useLocation } from '../app/router';
import { READY_MS, swap, tag } from '../app/transition';
import type { Shown } from '../member/model';
import { desktop } from '../app/local';
import { itemWindow, openWindow } from './native';
import { PARAM, paneTarget, withPane } from './model';
import './desktop.css';
import { Wait } from '../ui/wait';

/**
 * How wide a window shows the pane beside the list: the rail (256 px), a list column of 560 px or more, and a pane of
 * 400 px or more (desktop.css). The app's window opens this wide (lib.rs); a browser at 1280 keeps the page alone.
 */
export const WIDE = '(min-width: 1360px)';

type Block = { kind: string; from_path?: boolean; title: string; data: unknown; error?: unknown };
type Loaded = { path: string; shown: Shown | null; comments: Block | null; error?: unknown };

/**
 * The member page's own parts: its item view, its comments and its store of what the lists hold. Taken from its
 * chunk, which a member's page has loaded already, rather than imported here, which would split it in two.
 */
type Member = Pick<typeof import('../member/page'), 'ItemView' | 'ItemComments' | 'activityOfItem' | 'fromActivity' | 'fromBlock' | 'itemAt' | 'itemPath' | 'ITEM_BLOCKS'>;
let member: Member | null = null;
/**
 * Settles once the member page's parts are here; the layer draws nothing before. Named one by one, so the page's
 * chunk is asked for exports, not for a namespace object every other import of it would then unwrap.
 */
export const memberParts: Promise<boolean> = import('../member/page').then(
    ({ ItemView, ItemComments, activityOfItem, fromActivity, fromBlock, itemAt, itemPath, ITEM_BLOCKS }) => (
        (member = { ItemView, ItemComments, activityOfItem, fromActivity, fromBlock, itemAt, itemPath, ITEM_BLOCKS }), true
    ),
    () => false,
);
/** The member page's parts, once memberParts has settled with them. */
export const parts = () => member;
const activityOfItem = (id: string) => member?.activityOfItem(id);

const [wide, setWide] = createSignal(typeof matchMedia === 'function' && matchMedia(WIDE).matches);
/** The item's page as una-rs answered it, for the path the pane shows. */
const [loaded, setLoaded] = createSignal<Loaded | null>(null);
/** The link the pane was opened from, where focus goes back. */
let opener: HTMLElement | null = null;

const location = useLocation();
/** The path the address names in `?pane=`, when it is one the pane shows; read reactively. */
export const panePath = (): string | null => {
    const asked = new URLSearchParams(location.search).get(PARAM);
    return asked && paneTarget(asked) ? asked : null;
};
export const paneOpen = () => panePath() !== null && wide();

const pane = () => document.querySelector<HTMLElement>('[data-ui="detail-pane"]');
const article = () => pane()?.querySelector('[data-ui="item-view"]') ?? pane();
const cardOf = (id: string) =>
    document.querySelector(`main :is([data-ui="feed-card"], [data-ui="feed-row"])[data-item="${CSS.escape(id)}"]`) ??
    (opener?.isConnected ? opener.closest('[data-ui="feed-card"], [data-ui="feed-row"], [data-ui="notification"]') : null);

async function load(path: string): Promise<Loaded> {
    try {
        const page = await get<ResolvedPage>(`/layout/resolve?platform=web&path=${encodeURIComponent(path.split('#')[0]!)}`, AbortSignal.timeout(10_000));
        let shown: Shown | null = null;
        let comments: Block | null = null;
        for (const cell of page.cells) {
            for (const b of cell.blocks as Block[]) {
                if (b.error || b.data == null) continue;
                // The item its address names, not one an admin put beside it.
                if (b.kind in member!.ITEM_BLOCKS && b.from_path !== false && !shown) shown = member!.fromBlock(b.kind, b.data);
                else if (b.kind === 'social.comments' && !comments) comments = b;
            }
        }
        return { path, shown, comments };
    } catch (error) {
        return { path, shown: null, comments: null, error };
    }
}

/**
 * Opens `path` in the pane, from the link `from` in a card or row: the item's page is asked for, and the pane drawn
 * with it, or with what the feed held, as soon as there is something to draw (a moment at most).
 */
export async function openPane(path: string, from: HTMLElement | null) {
    const target = paneTarget(path);
    if (!target) return;
    opener = from;
    let pending: string | null = path;
    const answer = load(path).then((l) => (panePath() === path || pending === path ? setLoaded(l) : undefined));
    const held = !!activityOfItem(target.id);
    await Promise.race([answer, pause(held ? 0 : READY_MS)]);
    pending = null;
    const card = from?.closest('[data-ui="feed-card"], [data-ui="feed-row"], [data-ui="notification"]') ?? null;
    await swap(
        () => navigate(withPane(location, path), { replace: true, scroll: false }),
        'same',
        { old: () => tag(card, 'detail'), new: () => tag(article(), 'detail') },
        'pane',
    );
    pane()?.focus({ preventScroll: true });
}

/** Closes the pane: the item shrinks back into its card, and focus goes back to the link it was opened from. */
export function closePane(): boolean {
    const path = panePath();
    if (!path) return false;
    const id = paneTarget(path)?.id ?? '';
    const back = opener;
    void swap(
        () => navigate(withPane(location, null), { replace: true, scroll: false }),
        'same',
        { old: () => tag(article(), 'detail'), new: () => tag(cardOf(id), 'detail') },
        'pane',
    ).then(() => back?.isConnected && back.focus({ preventScroll: true }));
    opener = null;
    return true;
}

const Close = () => (
    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true">
        <path d="M6 6l12 12M18 6 6 18" />
    </svg>
);

/** The pane itself: mounted once by the desktop layer, drawn while the address names an item and the window is wide. */
export function Pane(): JSX.Element {
    // Drawn only once memberParts has settled with them (desktop/boot.tsx).
    const { ItemView, ItemComments } = member!;
    const query = typeof matchMedia === 'function' ? matchMedia(WIDE) : null;
    const changed = () => setWide(!!query?.matches);
    query?.addEventListener('change', changed);
    onCleanup(() => query?.removeEventListener('change', changed));
    // Narrow now, with a pane in the address: the item's own page. Not in an item's window, which has no pane.
    createEffect(
        () => (!wide() && !itemWindow() && panePath()) || null,
        (path) => {
            if (path) navigate(path, { replace: true });
        },
    );
    // Opened by its address (a reload, Back to the list): asked for here.
    createEffect(
        () => (wide() && !itemWindow() && panePath()) || null,
        (path) => {
            document.documentElement.toggleAttribute('data-pane', !!path);
            if (path && untrack(loaded)?.path !== path) void load(path).then((l) => panePath() === path && setLoaded(l));
        },
    );
    onCleanup(() => document.documentElement.removeAttribute('data-pane'));
    const shown = createMemo((): Shown | null => {
        const path = panePath();
        const target = path && paneTarget(path);
        if (!target) return null;
        const l = loaded();
        if (l?.path === path && l.shown) return l.shown;
        const a = activityOfItem(target.id);
        return a ? member!.fromActivity(a) : null;
    });
    const failed = createMemo(() => {
        const l = loaded();
        return l && l.path === panePath() && !l.shown ? l : null;
    });
    return (
        <Show when={paneOpen() && !itemWindow() ? panePath() : null} keyed>
            {(path) => (
                <aside class="detail-pane" data-ui="detail-pane" tabindex="-1" aria-label={t('web.desktop.pane')}>
                    <div class="detail-bar">
                        <a class="button ghost small" href={path} data-ui="detail-page">
                            {t('web.desktop.open_page')}
                        </a>
                        <Show when={desktop() && !itemWindow()}>
                            <button type="button" class="button ghost small" data-ui="detail-window" onClick={() => void openWindow(path).catch(() => {})}>
                                {t('web.desktop.open_window')}
                            </button>
                        </Show>
                        <span class="grow" />
                        <button type="button" class="button ghost icon small" data-ui="detail-close" aria-label={t('web.desktop.close_pane')} aria-keyshortcuts="Escape" onClick={() => closePane()}>
                            <Close />
                        </button>
                    </div>
                    <Show
                        when={shown()}
                        fallback={
                            <Show when={failed()} fallback={<Wait class="detail-wait" />}>
                                {(f) => (
                                    <p class="detail-failed" role="alert" data-ui="detail-failed">
                                        {problemText(f().error)}
                                    </p>
                                )}
                            </Show>
                        }
                    >
                        {(s) => (
                            <div class="detail-body">
                                <ItemView shown={s()} activity={activityOfItem(s().id)} />
                                <Show when={loaded()?.path === path && loaded()?.comments}>
                                    {(c) => (
                                        <div class="detail-comments">
                                            <ItemComments block={c()} item={s().id} canComment={s().may?.comment} activity={activityOfItem(s().id)} />
                                        </div>
                                    )}
                                </Show>
                            </div>
                        )}
                    </Show>
                </aside>
            )}
        </Show>
    );
}

/**
 * A press on a link in a card or a notification, in a wide window: its item opens in the pane rather than in the
 * list's place. Taken before the router (which leaves a press whose default was prevented), after nothing else: the
 * row's own handler (a notification marked read) still runs.
 */
export function takeClicks(): () => void {
    const press = (e: MouseEvent) => {
        if (!wide() || itemWindow() || e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
        const a = e.composedPath().find((el): el is HTMLAnchorElement => el instanceof HTMLAnchorElement);
        if (!a || a.target || a.hasAttribute('download') || !a.closest('main [data-ui="feed-card"], main [data-ui="feed-row"], main [data-ui="notification"]')) return;
        const url = new URL(a.href, document.baseURI);
        if (url.origin !== window.location.origin || url.search || member!.itemAt(window.location.pathname) || window.location.pathname.startsWith('/messages')) return;
        const path = url.pathname + url.hash;
        if (!paneTarget(path)) return;
        e.preventDefault();
        void openPane(path, a);
    };
    addEventListener('click', press, true);
    return () => removeEventListener('click', press, true);
}
