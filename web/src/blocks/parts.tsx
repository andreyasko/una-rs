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
import { backToApp } from '../app/back';
import { has, t } from '../app/i18n';
import { CardGlyph } from '../cards/glyphs';
import { Icon } from '../frame/icon';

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
    compact?: boolean;
    full?: boolean;
    /** The main column's last block: a list reads its next page as its end is scrolled to, as the feed does. */
    endless?: boolean;
};
export type BlockProps = { block: Block; search?: string; basePath?: string };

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

/** Where an item's page is, by its kind. */
export const itemHref = (kind: string, id: string) => `/${BASES[kind] ?? 'feed-posts'}/${id}`;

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
const LISTS = new Set(['post_list', 'album_list', 'event_list', 'media_list', 'discussion_list', 'profiles']);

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
            data-full={props.block.full ? 'true' : undefined}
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

export function ItemHeading(props: { top: boolean | undefined; class?: string; children: JSX.Element }): JSX.Element {
    return props.top ? <h2 class={props.class}>{props.children}</h2> : <h3 class={props.class}>{props.children}</h3>;
}

export function ActivityCard(props: { a: Activity; top?: boolean }): JSX.Element {
    const o = () => props.a.object;
    const href = () => itemHref(o().kind, o().id);
    return (
        <article class="item activity" data-id={props.a.id}>
            <Byline p={o().author ?? props.a.actor} at={o().published_at ?? props.a.created_at} href={href()} />
            <Show when={o().card.title}>
                <ItemHeading top={props.top}>
                    <a href={href()}>{o().card.title}</a>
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
        </article>
    );
}

/**
 * An item's way back, in its page's header (member/page-header.tsx; docs/list-navigation.md, "An item's way back"),
 * the twin of crates/una-web/templates/up_bar.html: Back, and the places the item is in (`ResolvedPage.up`, nearest
 * last). Back goes back in history when the reader came from inside the app, so the list is as they left it; opened
 * from outside, it goes to the nearest place instead, as its link says. Each place has its page's or its category's
 * icon before its name. A phone shows the nearest place alone. A place not named yet (the page is still asked for) is Back's alone.
 */
type Crumb = Schemas['HeaderBreadcrumb'];

const labelOf = (c: Crumb) => c.label || (c.label_key && has(c.label_key) ? t(c.label_key) : (c.label_key ?? ''));

export function UpBar(props: { up: Crumb[]; size?: 'mini' | 'small' }): JSX.Element {
    const named = () => props.up.filter((c) => labelOf(c));
    const nearest = () => props.up[props.up.length - 1]?.path ?? '/';
    const back = (e: MouseEvent) => {
        const delta = backToApp();
        if (delta === null || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
        e.preventDefault();
        history.go(delta);
    };
    return (
        <nav class="up-bar" data-ui="item-up" aria-label={t('web.page.breadcrumbs')}>
            <a class={`button ghost ${props.size ?? 'small'} icon up-back`} href={nearest()} data-ui="item-back" aria-label={t('web.item.back')} onClick={back}>
                <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                    <path d="m15 18-6-6 6-6" />
                </svg>
            </a>
            <ol class="up-crumbs">
                <For each={named()}>
                    {(c) => (
                        <li class="up-crumb">
                            <a class="page-head-crumb" href={c.path ?? '/'}>
                                {/* An icon this build doesn't have is a folder, as in the categories' list. */}
                                <Show when={c.icon}>{(icon) => <Icon name={icon()} or="folder" />}</Show>
                                <span>{labelOf(c)}</span>
                            </a>
                        </li>
                    )}
                </For>
            </ol>
        </nav>
    );
}
