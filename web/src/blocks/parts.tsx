/**
 * What every block component shares: the twins of the server's
 * `crates/una-web/templates/macros.html`, rendering the same trees, and the
 * helpers its templates call (`crates/una-web/src/public/render.rs`). The
 * snapshot guardrail (scripts/test-blocks.mjs, docs/web-public.md) holds
 * each component and its template to one tree; change both together.
 */
import { createMemo, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { profilePath } from '../app/embedded';
import { t } from '../app/i18n';
import { CardGlyph } from '../cards/glyphs';

export type BlockDesign = Schemas['BlockDesign'];

/** A block as a component gets it: its kind, its title in words, the endpoint's answer. */
/** `heading` when the block's title is the page's `<h1>` (no block on the page draws its own). */
export type Block = {
    kind: string;
    title: string;
    data: unknown;
    heading?: boolean;
    design?: BlockDesign | null;
    endpoint?: string | null;
    /** Where a facet's links go: the page it's on when that shows its list, else the list's own page. */
    target?: string | null;
    /** The params the page's address sets on it (`sort`, `category`): what the list's Display menu offers. */
    address?: string[];
    /** What the page's own view sets of `address`, and the section's views of the list (lists/views.tsx). */
    preset?: Record<string, unknown>;
    views?: { path: string; params: Record<string, unknown> }[];
    /** Whether the page's `?q=` searches the list (lists/search.tsx). */
    searchable?: boolean;
    /** The page's header shows the list's views, so the list draws no bar of its own. */
    hosted?: boolean;
    /** The page's header has its name and cover (an event's page). */
    headed?: boolean;
    compact?: boolean;
    /** Where the page is, on a guest's: what a link to sign in comes back to. */
    path?: string;
    /** The main column's last block: a list reads its next page as its end is scrolled to, as the feed does. */
    endless?: boolean;
};
/** `member` when a member's page draws it: dates are then in their language and time zone, not as the server wrote them. */
export type BlockProps = { block: Block; search?: string; basePath?: string; member?: boolean };

type Profile = Schemas['Profile'];
type Media = Schemas['Media'];
type Activity = Schemas['Activity'];

/** Where a profile's page is, by its type, as the server's `profile_href`: `/people/12`, `/groups/3`. */
export const profileHref = profilePath;

const BASES: Record<string, string> = {
    post: 'posts',
    discussion: 'discussions',
    feed_post: 'feed-posts',
    photo: 'photos',
    video: 'videos',
    file: 'files',
    album: 'albums',
    event: 'events',
};

/** Where an item's page is, by its kind; none for a kind a site adds, which has no page here. */
export const itemPath = (kind: string, id: string) => (BASES[kind] ? `/${BASES[kind]}/${id}` : undefined);

/** The same for a list's own kinds, which all have one. */
export const itemHref = (kind: string, id: string) => itemPath(kind, id)!;

/** The day of a timestamp, as the server writes it. */
export const day = (at: string) => at.slice(0, 10);

/** Formats milliseconds as `m:ss` or `h:mm:ss` matching `duration` filter in `render.rs`. */
export function formatDuration(ms: number | null | undefined): string {
    if (typeof ms !== 'number' || !Number.isFinite(ms) || ms <= 0) return '';
    const totalSecs = Math.floor(ms / 1000);
    const hours = Math.floor(totalSecs / 3600);
    const mins = Math.floor((totalSecs % 3600) / 60);
    const secs = totalSecs % 60;
    const pad = (n: number) => String(n).padStart(2, '0');
    return hours > 0 ? `${hours}:${pad(mins)}:${pad(secs)}` : `${mins}:${pad(secs)}`;
}

/** Uppercase initial character matching `initial` filter in `render.rs`. */
export function initial(name: string | null | undefined): string {
    const trimmed = (name ?? '').trim();
    if (!trimmed) return '?';
    const first = [...trimmed][0];
    return first ? first.toUpperCase() : '?';
}

/** A media row's URL at `size`, falling back as the server's `media_src` does. */
export function mediaSrc(m: Media | null | undefined, size: string): string {
    if (!m) return '';
    const variant = (name: string) => m.variants?.[name]?.url ?? '';
    if (size === 'large' || size === 'medium' || size === 'thumb') {
        for (const name of [size, 'large', 'medium', 'thumb', 'poster']) if (variant(name)) return variant(name);
        return m.kind === 'image' ? m.url : '';
    }
    if (size === 'mp4') return variant('mp4') || (m.kind === 'video' ? m.url : '');
    return variant(size);
}

/** The renderers that draw a list, which say so when it has nothing (as templates/macros.html's frame does). */
const LISTS = new Set(['post_list', 'album_list', 'event_list', 'media_list', 'discussion_list', 'profiles', 'attendees']);

/**
 * `empty`, what a list shows in place of "Nothing here yet" when it has nothing (lists/empty.tsx); `count`, how many
 * rows it shows now, where that can differ from what the server answered (the last one deleted).
 */
export function Frame(props: { block: Block; renderer: string; surface?: 'card' | 'canvas'; empty?: JSX.Element; count?: number; children: JSX.Element }): JSX.Element {
    const d = () => props.block.design;
    const answered = () => (props.block.data as { items?: unknown[] } | null)?.items?.length;
    const empty = () => LISTS.has(props.renderer) && answered() !== undefined && (props.count ?? answered()) === 0;
    // Chosen in its frame, or hidden on desktop; else a kind has its own.
    const padding = () => {
        const design = d();
        if (design?.frame?.padding === false || design?.padding_hidden_on?.includes('desktop')) return 'off';
        return design?.frame ? 'on' : undefined;
    };
    const isCanvas = () => {
        const design = d();
        if (design?.frame?.bg === true) return false;
        // A side column's block is a card whatever its kind, unless its frame has none.
        return (
            (props.surface === 'canvas' && !props.block.compact) ||
            design?.frame?.bg === false ||
            design?.bg_hidden_on?.includes('desktop') === true
        );
    };
    const hideTitle = () =>
        d()?.frame?.title === false || d()?.title_hidden_on?.includes('desktop') === true;
    const heading = createMemo(() => !!props.block.heading);
    const titleEl = () =>
        heading() ? <h1 class="block-title">{props.block.title}</h1> : <h2 class="block-title">{props.block.title}</h2>;

    return (
        <section
            class={`block block-${props.renderer}`}
            data-kind={props.block.kind}
            data-surface={isCanvas() ? 'canvas' : undefined}
            data-padding={padding()}
            data-compact={props.block.compact ? 'true' : undefined}
        >
            <Show
                when={props.block.title && !hideTitle()}
                fallback={
                    // The page's own heading stays for screen readers where the frame hides it.
                    <Show when={props.block.title && heading()}>
                        <h1 class="visually-hidden">{props.block.title}</h1>
                    </Show>
                }
            >
                <Show when={d()?.more_path} fallback={titleEl()}>
                    {(more) => (
                        <div class="block-head">
                            {titleEl()}
                            <a class="block-more" href={more()}>
                                {t('web.block.see_all')}
                            </a>
                        </div>
                    )}
                </Show>
            </Show>
            {props.children}
            <Show when={empty()}>
                {props.empty ?? (
                    <p class="block-empty muted" data-ui="block-empty">
                        {t('web.block.empty')}
                    </p>
                )}
            </Show>
        </section>
    );
}

export function Avatar(props: { p: { avatar?: string | null; display_name?: string | null } }): JSX.Element {
    return (
        <Show
            when={props.p.avatar}
            fallback={
                <span class="avatar-monogram" aria-hidden="true">
                    {initial(props.p.display_name)}
                </span>
            }
        >
            <img class="avatar" src={`${props.p.avatar}?size=thumb`} alt="" width="40" height="40" />
        </Show>
    );
}

export function CardAvatar(props: { p: { avatar?: string | null; display_name?: string | null } | null | undefined }): JSX.Element {
    return (
        <Show when={props.p}>
            {(p) => (
                <Show
                    when={p().avatar}
                    fallback={
                        <span class="avatar-monogram mini" aria-hidden="true">
                            {initial(p().display_name)}
                        </span>
                    }
                >
                    <img class="avatar mini" src={`${p().avatar}?size=thumb`} alt="" width="20" height="20" />
                </Show>
            )}
        </Show>
    );
}

/** A guest's votes, and a member's until the list's controls come: the live capsule's shape and size, so nothing shifts when it is swapped in. */
export function ScoreStatic(props: { score: number }): JSX.Element {
    return (
        <span class="button-group pill bordered score-capsule compact static" data-ui="score-capsule">
            <span class="button ghost icon mini" aria-hidden="true">
                <CardGlyph name="up" size={16} />
            </span>
            <span class="score-value" data-ui="score">
                {props.score}
            </span>
            <span class="button ghost icon mini" aria-hidden="true">
                <CardGlyph name="down" size={16} />
            </span>
        </span>
    );
}

/** Who and when. The date is the server's, a plain day, unless a member's page words it (`when`). */
export function Byline(props: { p: Profile | null | undefined; at: string | null | undefined; href?: string | null; when?: JSX.Element }): JSX.Element {
    const when = () => props.when ?? <time datetime={props.at ?? ''}>{day(props.at ?? '')}</time>;
    return (
        <p class="byline">
            <Show when={props.p}>
                {(p) => (
                    <>
                        <Avatar p={p()} />
                        <a class="author" href={profileHref(p())}>
                            {p().display_name}
                        </a>
                    </>
                )}
            </Show>
            <Show when={props.at}>
                <Show when={props.href} fallback={when()}>
                    <a class="when" href={props.href ?? ''}>
                        {when()}
                    </a>
                </Show>
            </Show>
        </p>
    );
}

export function Image(props: { m: Media | null | undefined; alt: string }): JSX.Element {
    const src = () => mediaSrc(props.m, 'large');
    return (
        <Show when={src()}>
            <img src={src()} alt={props.alt} loading="lazy" />
        </Show>
    );
}

/** A poll as it stands, to be read: voting is a member's (social/poll.tsx). */
export function Poll(props: { poll: Schemas['Poll'] | null | undefined }): JSX.Element {
    return (
        <Show when={props.poll}>
            {(p) => (
                <section data-ui="poll">
                    <p>
                        <strong>{p().question}</strong>
                    </p>
                    <Show
                        when={p().results_visible}
                        fallback={
                            <ul>
                                <For each={p().options}>{(o) => <li>{o.title}</li>}</For>
                            </ul>
                        }
                    >
                        <dl class="info">
                            <For each={p().options}>
                                {(o) => (
                                    <>
                                        <dt>{o.title}</dt>
                                        <dd>{o.votes}</dd>
                                    </>
                                )}
                            </For>
                        </dl>
                    </Show>
                    <p class="muted small">
                        {t('web.social.votes')}: {p().voters}
                        <Show when={!p().results_visible}> · {t('web.poll.hidden')}</Show>
                    </p>
                </section>
            )}
        </Show>
    );
}

export function ItemHeading(props: { top: boolean | undefined; class?: string; children: JSX.Element }): JSX.Element {
    return props.top ? <h2 class={props.class}>{props.children}</h2> : <h3 class={props.class}>{props.children}</h3>;
}

export function ActivityCard(props: { a: Activity; top?: boolean }): JSX.Element {
    const o = () => props.a.object;
    const href = () => itemPath(o().kind, o().id);
    return (
        <article class="item activity" data-id={props.a.id}>
            <Byline p={o().author ?? props.a.actor} at={o().published_at ?? props.a.created_at} href={href()} />
            <Show when={o().card.title}>
                <ItemHeading top={props.top}>
                    <Show when={href()} fallback={o().card.title}>
                        <a href={href()}>{o().card.title}</a>
                    </Show>
                </ItemHeading>
            </Show>
            <Show
                when={o().card.body_html}
                fallback={
                    <Show when={o().card.text}>
                        <p class="text">{o().card.text}</p>
                    </Show>
                }
            >
                <div class="body prose" innerHTML={o().card.body_html ?? ''} />
            </Show>
            <Show when={o().media.length}>
                <div class="media">
                    <For each={o().media}>{(m) => <Image m={m} alt="" />}</For>
                </div>
            </Show>
            <Poll poll={o().poll} />
        </article>
    );
}
