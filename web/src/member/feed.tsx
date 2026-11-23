/**
 * A feed for a member (docs/web-member.md, "Feeds"): the block's first
 * page, which the page came with, then older pages by the block's own
 * endpoint and its cursor, asked for as the reader nears the end and by a
 * button that is always there; and what arrives while it is read, held
 * behind "N new posts" at the top so nothing being read moves.
 *
 * Each activity is its prebuilt document as the feed answered it: a page
 * of twenty is one request, and a card asks for nothing.
 */
import { createSignal, For, onCleanup, onSettled, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { arrival } from '../app/router';
import { Frame, profileHref } from '../blocks/parts';
import { feedSource, fromActivity, itemPath, olderPath, type Activity, type Posting } from './model';
import { Body, Counts, kindName, Links, MediaList, PollView, Who } from './parts';
import { ComposerSlot, editing, ItemActions, ItemEdit } from './seams';
import { activity, openFeed, older, restart, showFresh } from './store';

type Page = Schemas['Page_Activity'];

/** One activity as a card: who reposted it, the item with its author, what is attached, the counts, and the action row's place. */
export function FeedCard(props: { a: Activity }): JSX.Element {
    const shown = () => fromActivity(props.a);
    const href = () => itemPath(shown().kind, shown().id);
    const label = () => `feed-who-${props.a.id}`;
    const kept = () => (props.a.promoted ? 'promoted' : props.a.pinned || props.a.sticky ? 'pinned' : null);
    let card: HTMLElement | undefined;
    const edit = editing(() => card);
    return (
        <article class="item feed-card" data-ui="feed-card" data-id={props.a.id} data-item={shown().id} data-kind={shown().kind} tabindex="-1" aria-labelledby={label()} ref={(el: HTMLElement) => (card = el)}>
            <Show when={props.a.verb === 'reposted' || kept() || shown().kind !== 'feed_post'}>
                <p class="card-notes">
                    <Show when={kept()}>{(k) => <span class="chip accent">{t(`web.feed.${k()}`)}</span>}</Show>
                    <Show when={shown().kind !== 'feed_post'}>
                        <span class="chip" data-ui="kind">
                            {kindName(shown().kind)}
                        </span>
                    </Show>
                    <Show when={props.a.verb === 'reposted'}>
                        <span class="reposted" data-ui="reposted">
                            <Show when={props.a.actor} fallback={t('web.feed.reposted_anonymous')}>
                                {(actor) => (
                                    <>
                                        <a href={profileHref(actor())}>{actor().display_name}</a> {t('web.feed.reposted')}
                                    </>
                                )}
                            </Show>
                        </span>
                    </Show>
                </p>
            </Show>
            <Who shown={shown()} href={href()} labelId={label()} />
            <Show when={shown().title}>
                <h3 class="card-title">
                    <Show when={href()} fallback={shown().title}>
                        <a href={href() ?? ''}>{shown().title}</a>
                    </Show>
                </h3>
            </Show>
            <Show when={edit.on()} fallback={<Body shown={shown()} clamp />}>
                <ItemEdit shown={shown()} done={edit.stop} />
            </Show>
            <MediaList media={shown().media} alt={shown().title} href={href()} />
            <Show when={shown().poll}>{(poll) => <PollView poll={poll()} />}</Show>
            <Links links={shown().links} />
            <Counts shown={shown()} commentsHref={href() ? `${href()}#comments` : null} />
            <ItemActions shown={shown()} activity={props.a} where="card" onEdit={edit.start} />
        </article>
    );
}

/** The card of the activity `id`, while the store has it: one the viewer may no longer see is gone from the list by itself. */
function Held(props: { id: string }): JSX.Element {
    return <Show when={activity(props.id)}>{(a) => <FeedCard a={a()} />}</Show>;
}

export function LiveFeed(props: { kind: string; title: string; endpoint: string | null; data: Page; main: boolean; group?: Posting | null }): JSX.Element {
    const endpoint = props.endpoint ?? props.kind;
    const source = feedSource(props.kind, props.endpoint);
    // By Back the feed is as it was left; by a link it starts from the page's fresh first page.
    const feed = openFeed(endpoint, source, props.data, !arrival.back);
    const [said, setSaid] = createSignal('');
    let list: HTMLOListElement | undefined;
    let more: HTMLDivElement | undefined;
    /** Looks at the button again: a page that left it in view asks for the next. */
    let rewatch = () => {};

    const focusCard = (id: string | undefined) =>
        id && queueMicrotask(() => requestAnimationFrame(() => list?.querySelector<HTMLElement>(`[data-id="${CSS.escape(id)}"]`)?.focus()));

    async function loadOlder(pressed: boolean) {
        const cursor = feed.now.next;
        const path = cursor ? olderPath(endpoint, cursor) : null;
        if (!path || feed.loading()) return;
        feed.setLoading(true);
        feed.setFailed(null);
        try {
            const { first, added } = older(feed, await get<Page>(path));
            setSaid(added > 0 ? t('web.feed.loaded', { count: added }) : t('web.feed.end'));
            // By the button, focus follows to the first of them: the button has moved below. By scrolling, nothing moves.
            if (pressed && first) focusCard(first);
            else if (added > 0) rewatch();
        } catch (e) {
            feed.setFailed(e);
        } finally {
            feed.setLoading(false);
        }
    }

    async function showNew() {
        if (feed.now.gap) {
            // More arrived than the stream carries: the feed from its top, as the API answers it now.
            try {
                const path = endpoint.startsWith('/api/v1/') ? endpoint.slice('/api/v1'.length) : null;
                if (!path) return;
                focusCard(restart(feed, await get<Page>(path)));
            } catch (e) {
                feed.setFailed(e);
            }
            return;
        }
        const { first, shown } = showFresh(feed);
        setSaid(t('web.feed.shown', { count: shown }));
        focusCard(first);
    }

    // The next page is asked for as its button comes within a screen of the view; the button stays for keyboards.
    onSettled(() => {
        if (!props.main || !more || typeof IntersectionObserver === 'undefined') return;
        const watch = new IntersectionObserver((entries) => entries.some((e) => e.isIntersecting) && void loadOlder(false), { rootMargin: '600px 0px' });
        watch.observe(more);
        rewatch = () => more && (watch.unobserve(more), watch.observe(more));
        onCleanup(() => watch.disconnect());
    });

    const waiting = () => feed.state().fresh.length;
    return (
        <Frame block={{ kind: props.kind, title: props.title, data: null }} renderer="feed">
            <div class="live-feed" data-ui="feed" data-feed={props.kind} data-endpoint={endpoint}>
                <Show when={props.main}>
                    <ComposerSlot source={source} group={props.group} />
                </Show>
                {/* What changed, said once: new posts waiting, older ones loaded, the end. */}
                <p class="visually-hidden" role="status" aria-live="polite" data-ui="feed-status">
                    {waiting() > 0 ? t('web.feed.new', { count: waiting() }) : said()}
                </p>
                <div class="feed-body">
                    {/* Always there and no taller than nothing, so the button showing moves no post. */}
                    <div class="feed-new">
                        <Show when={waiting() > 0 || feed.state().gap}>
                            <button type="button" class="button primary small" data-ui="feed-new" onClick={() => void showNew()}>
                                {feed.state().gap ? t('web.feed.new_many') : t('web.feed.new', { count: waiting() })}
                            </button>
                        </Show>
                    </div>
                    <Show
                        when={feed.state().ids.length}
                        fallback={
                            <p class="muted feed-empty" data-ui="feed-empty">
                                {t('web.feed.empty')}
                            </p>
                        }
                    >
                        <ol class="feed feed-list" ref={(el) => (list = el)} aria-busy={feed.loading() ? 'true' : undefined}>
                            <For each={feed.state().ids}>
                                {(id) => (
                                    <li>
                                        <Held id={id} />
                                    </li>
                                )}
                            </For>
                        </ol>
                    </Show>
                </div>
                <Show when={feed.failed()}>
                    <p class="form-error" role="alert" data-ui="feed-error">
                        {problemText(feed.failed())}
                    </p>
                </Show>
                <div class="feed-more" ref={(el) => (more = el)}>
                    <Show
                        when={feed.state().next}
                        fallback={
                            <Show when={feed.state().ids.length > 0 && props.main}>
                                <p class="muted" data-ui="feed-end">
                                    {t('web.feed.end')}
                                </p>
                            </Show>
                        }
                    >
                        {/* aria-disabled, not disabled, while loading: a disabled button drops focus. */}
                        <button type="button" class="button" data-ui="feed-older" aria-disabled={feed.loading() ? 'true' : undefined} onClick={() => void loadOlder(true)}>
                            {feed.loading() ? t('web.feed.loading') : feed.failed() ? t('web.retry') : t('web.feed.older')}
                        </button>
                    </Show>
                </div>
            </div>
        </Frame>
    );
}
