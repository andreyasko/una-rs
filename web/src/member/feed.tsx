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
import { get, Problem, type Schemas } from '../app/api';
import { t } from '../app/i18n';
import * as outbox from '../app/outbox';
import { problemText } from '../app/problems';
import { me } from '../app/session';
import { limitedWords } from '../frame/standing';
import { draftKey, writeDraft, type DraftPoll } from '../compose/draft';
import { arrival } from '../app/router';
import { Frame, profileHref } from '../blocks/parts';
import { Segmented } from '../ui/segmented';
import { compactThumb, feedDensity, setFeedDensity } from './feed-density';
import { feedSource, fromActivity, itemPath, olderPath, type Activity, type Profile, type Shown } from './model';
import { Body, Counts, kindName, Links, MediaList, Who } from './parts';
import { editing, ItemActions, ItemEdit, ItemPoll } from './seams';
import { activity, drawing, openFeed, older, restart, showFresh } from './store';

type Page = Schemas['Page_Activity'];

const LayoutListIcon = () => (
    <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <rect width="7" height="7" x="3" y="3" rx="1" />
        <rect width="7" height="7" x="3" y="14" rx="1" />
        <path d="M14 4h7" />
        <path d="M14 9h7" />
        <path d="M14 15h7" />
        <path d="M14 20h7" />
    </svg>
);

const Rows2Icon = () => (
    <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <rect width="18" height="18" x="3" y="3" rx="2" />
        <path d="M3 12h18" />
    </svg>
);

/** One activity as a card: who reposted it, the item with its author, what is attached, the counts, and the action row's place. */
export function FeedCard(props: { a: Activity; compact?: boolean }): JSX.Element {
    const shown = () => fromActivity(props.a);
    const href = () => itemPath(shown().kind, shown().id);
    const label = () => `feed-who-${props.a.id}`;
    const kept = () => (props.a.promoted ? 'promoted' : props.a.pinned || props.a.sticky ? 'pinned' : null);
    let card: HTMLElement | undefined;
    const edit = editing(() => card);
    const compact = () => !!props.compact && !edit.on();
    const thumb = () => (compact() ? compactThumb(shown()) : null);
    return (
        <article
            class="item u-card feed-card"
            data-ui="feed-card"
            data-id={props.a.id}
            data-item={shown().id}
            data-kind={shown().kind}
            data-compact={compact() ? 'true' : undefined}
            tabindex="-1"
            aria-labelledby={label()}
            ref={(el: HTMLElement) => (card = el)}
        >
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
                            <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                                <path d="m2 9 3-3 3 3" />
                                <path d="M13 18H7a2 2 0 0 1-2-2V6" />
                                <path d="m22 15-3 3-3-3" />
                                <path d="M11 6h6a2 2 0 0 1 2 2v10" />
                            </svg>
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
            <Show
                when={compact()}
                fallback={
                    <>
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
                        <ItemPoll shown={shown()} />
                        <Links links={shown().links} />
                    </>
                }
            >
                <div class="feed-compact-row" data-ui="feed-compact-row">
                    <div class="feed-compact-copy">
                        <Show when={shown().title}>
                            <h3 class="card-title">
                                <Show when={href()} fallback={shown().title}>
                                    <a href={href() ?? ''}>{shown().title}</a>
                                </Show>
                            </h3>
                        </Show>
                        <Body shown={shown()} clamp />
                    </div>
                    <Show when={thumb()}>
                        {(src) => (
                            <Show
                                when={href()}
                                fallback={
                                    <span class="feed-compact-thumb u-media-well" data-ui="feed-compact-thumb">
                                        <img src={src()} alt="" loading="lazy" />
                                    </span>
                                }
                            >
                                {(to) => (
                                    <a class="feed-compact-thumb u-media-well" href={to()} data-ui="feed-compact-thumb" aria-label={shown().title || kindName(shown().kind)}>
                                        <img src={src()} alt="" loading="lazy" />
                                    </a>
                                )}
                            </Show>
                        )}
                    </Show>
                </div>
            </Show>
            <Counts shown={shown()} commentsHref={href() ? `${href()}#comments` : null} />
            <ItemActions shown={shown()} activity={props.a} where="card" onEdit={edit.start} />
        </article>
    );
}

/** The feeds whose emptiness is the viewer's: what they follow, and what is popular for them. */
const VIEWERS_FEEDS = new Set(['timeline.home', 'timeline.for_you', 'timeline.hot', 'timeline.public']);

/**
 * An empty feed, saying why (docs/web-frame.md, "Standing"): for a viewer whose standing limits them, the reason, as
 * the frame's notice says what to do; for a member's own home with nothing in it, people to follow; else nothing yet.
 * The server answers an empty page either way: the client tells them apart by `me().standing`.
 */
function FeedEmpty(props: { kind: string }): JSX.Element {
    const limited = () => (VIEWERS_FEEDS.has(props.kind) ? limitedWords('feed') : null);
    const cold = () => !limited() && !!me() && (props.kind === 'timeline.home' || props.kind === 'timeline.for_you');
    return (
        <Show
            when={limited()}
            fallback={
                <Show
                    when={cold()}
                    fallback={
                        <p class="muted feed-empty" data-ui="feed-empty">
                            {t('web.feed.empty')}
                        </p>
                    }
                >
                    <div class="feed-empty" data-ui="feed-empty" data-reason="cold">
                        <p class="feed-empty-title">{t('web.feed.cold.title')}</p>
                        <p class="muted">{t('web.feed.cold.text')}</p>
                        <a class="button small primary" href="/people" data-ui="feed-find-people">
                            {t('web.feed.cold.find')}
                        </a>
                    </div>
                </Show>
            }
        >
            {(words) => (
                <p class="muted feed-empty" data-ui="feed-empty" data-reason={me()?.standing?.state ?? undefined}>
                    {words()}
                </p>
            )}
        </Show>
    );
}

/** What a pending post says of itself, by its state in the outbox. */
export function pendingWords(e: outbox.Entry): string {
    switch (e.state) {
        case 'sending':
            return t('web.outbox.posting');
        case 'waiting':
            return outbox.waiting() === 'offline' ? t('web.outbox.post_waiting') : t('web.outbox.post_not_sent');
        case 'sign_in':
            return t('web.outbox.sign_in');
        case 'unsure':
            return t('web.outbox.unsure');
        case 'expired':
            return t('web.outbox.expired');
        case 'refused':
            return problemText(new Problem(e.status ?? 0, e.code ?? 'internal'));
        case 'void':
            return t('web.outbox.void');
    }
}

/**
 * Edit, on a post the server refused (as on a refused message): its words go back into the composer of the place it
 * was written for, as that place's draft, and the pending card goes. The composer there opens with it.
 */
function editRefused(e: outbox.Entry): void {
    const body = (e.body ?? {}) as { body_html?: string; audience?: string | null; selected_roles?: string[]; context_id?: string | null; poll?: DraftPoll | null };
    const m = me();
    const profile = m?.active_profile_id;
    if (!m || !profile) return;
    const into = body.context_id ?? null;
    writeDraft(draftKey(m.account.id, profile, into ? `new-${into}` : 'new'), {
        html: body.body_html ?? '',
        audience: body.audience ?? null,
        roles: body.selected_roles ?? [],
        poll: body.poll ?? null,
    });
    outbox.dismiss(e.key);
    const slot = document.querySelector<HTMLElement>(into ? `[data-ui="composer-slot"][data-context="${CSS.escape(into)}"]` : '[data-ui="composer-slot"]:not([data-context])');
    slot?.querySelector<HTMLElement>('[data-ui="compose-open"]')?.click();
}

/**
 * A post the member made that isn't on the server yet (the outbox's, app/outbox.ts): drawn as its card will be, its
 * text as written, and in its action row's place what became of it, with Try again, Send again or Discard. The
 * server's card takes its place in the same moment (store.ts `arrived`, from the outbox's answer).
 */
function PendingPost(props: { e: outbox.Entry }): JSX.Element {
    const meta = () => (props.e.meta ?? {}) as { author?: Profile | null; text?: string };
    const shown = (): Shown => ({
        id: '',
        kind: 'feed_post',
        title: '',
        author: meta().author ?? null,
        anonymous: false,
        audience: 'public',
        at: new Date(props.e.at).toISOString(),
        body_html: null,
        text: meta().text ?? '',
        media: [],
        poll: null,
        links: [],
        counts: { reactions: 0, comments: 0, reposts: null, views: null, score: null },
        may: null,
        mine: { reaction: null, vote: null, favorited: false },
        event: null,
        marks: [],
        whole: false,
    });
    const label = () => `feed-pending-${props.e.key}`;
    return (
        <article class="item u-card feed-card" data-ui="feed-pending" data-key={props.e.key} data-state={props.e.state} aria-busy={props.e.state === 'sending' ? 'true' : undefined} aria-labelledby={label()}>
            <Who shown={shown()} labelId={label()} />
            {/* Its paragraphs as the server's card will have them, as text: drawn at the size it will be. */}
            <div class="item-body body clamp" data-ui="pending-body">
                <For each={(meta().text ?? '').split('\n')}>{(line) => <p>{line}</p>}</For>
            </div>
            <div class="social-bar pending-bar" data-ui="pending-bar">
                <span class={props.e.state === 'refused' || props.e.state === 'void' ? 'form-error' : 'muted'} role="status" data-ui="pending-words">
                    {pendingWords(props.e)}
                </span>
                <Show when={props.e.state === 'waiting'}>
                    <button type="button" class="button ghost small" data-ui="pending-retry" onClick={() => outbox.retry(props.e.key)}>
                        {t('web.retry')}
                    </button>
                </Show>
                <Show when={props.e.state === 'unsure' || props.e.state === 'expired'}>
                    <button type="button" class="button ghost small" data-ui="pending-resend" onClick={() => outbox.retry(props.e.key)}>
                        {t('web.outbox.send_again')}
                    </button>
                </Show>
                <Show when={props.e.state === 'refused'}>
                    <button type="button" class="button ghost small" data-ui="pending-edit" onClick={() => editRefused(props.e)}>
                        {t('web.messages.edit')}
                    </button>
                </Show>
                <Show when={props.e.state !== 'sending'}>
                    <button type="button" class="button ghost small" data-ui="pending-discard" onClick={() => outbox.dismiss(props.e.key)}>
                        {t('web.compose.discard')}
                    </button>
                </Show>
            </div>
        </article>
    );
}

/** The card of the activity `id`, while the store has it: one the viewer may no longer see is gone from the list by itself. */
function Held(props: { id: string; compact?: boolean }): JSX.Element {
    return <Show when={activity(props.id)}>{(a) => <FeedCard a={a()} compact={props.compact} />}</Show>;
}

export function LiveFeed(props: { kind: string; title: string; endpoint: string | null; design?: Schemas['BlockDesign'] | null; data: Page; main: boolean }): JSX.Element {
    const endpoint = props.endpoint ?? props.kind;
    const source = feedSource(props.kind, props.endpoint);
    // By Back, and by a link to a page this tab held, the feed is as it was left (what is new since comes behind
    // "N new posts", store.ts `refreshed`); by a link to a page asked for anew it starts from its fresh first page.
    const feed = openFeed(endpoint, source, props.data, !(arrival.back || drawing.held));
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
        return () => watch.disconnect();
    });

    const waiting = () => feed.state().fresh.length;
    // The member's own posts not on the server yet, at the top of the feeds they will be in: the home (and the mix
    // made of it), and the timeline of the profile or group they go to.
    const takes = (e: outbox.Entry): boolean => {
        if (source.kind === 'timeline.home' || source.kind === 'timeline.for_you') return true;
        if (source.kind !== 'timeline.profile' || !source.owner) return false;
        const into = (e.body as { context_id?: string } | null)?.context_id ?? (e.meta as { author?: Profile | null } | null)?.author?.id;
        return into === source.owner;
    };
    const pending = () => outbox.entries().filter((e) => e.kind === 'post' && !outbox.isOwn(e.key) && takes(e)).sort((a, b) => b.at - a.at);
    return (
        <Frame block={{ kind: props.kind, title: props.title, design: props.design, endpoint: props.endpoint, data: null }} renderer="feed" surface="canvas">
            <div class="live-feed" data-ui="feed" data-feed={props.kind} data-endpoint={endpoint} data-feed-density={feedDensity()}>
                <div class="feed-density-bar" data-ui="feed-density-bar">
                    <Segmented
                        ui="feed-density"
                        label={t('web.feed.view.label')}
                        value={feedDensity()}
                        options={[
                            { value: 'full', label: t('web.feed.view.full'), icon: LayoutListIcon, ui: 'feed-density-full' },
                            { value: 'compact', label: t('web.feed.view.compact'), icon: Rows2Icon, ui: 'feed-density-compact' },
                        ]}
                        onValueChange={(v) => setFeedDensity(v === 'compact' ? 'compact' : 'full')}
                    />
                </div>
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
                    <Show when={feed.state().ids.length || pending().length} fallback={<FeedEmpty kind={props.kind} />}>
                        <ol class="feed feed-list" ref={(el) => (list = el)} aria-busy={feed.loading() ? 'true' : undefined}>
                            {/* In the list's own rows, so the server's card takes the first row the pending one had. */}
                            <For each={pending()} keyed={(e: outbox.Entry) => e.key}>
                                {(e) => (
                                    <li>
                                        <PendingPost e={e()} />
                                    </li>
                                )}
                            </For>
                            <For each={feed.state().ids}>
                                {(id) => (
                                    <li>
                                        <Held id={id} compact={feedDensity() === 'compact'} />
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
                {/* While the main feed loads more as it is scrolled, or hasn't its first page yet, the site's footer steps
                    aside (frame/footer.tsx): it comes once the feed is known to end, and is never shown and then taken away. */}
                <div class="feed-more" ref={(el) => (more = el)} data-endless={props.main && (feed.state().next || (feed.loading() && !feed.state().ids.length)) ? '' : undefined}>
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
