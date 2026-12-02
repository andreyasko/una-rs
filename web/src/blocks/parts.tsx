/**
 * What every block component shares: the twins of the server's
 * `crates/una-web/templates/macros.html`, rendering the same trees, and the
 * helpers its templates call (`crates/una-web/src/public/render.rs`). The
 * snapshot guardrail (scripts/test-blocks.mjs, docs/web-public.md) holds
 * each component and its template to one tree; change both together.
 */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { profilePath } from '../app/embedded';

/** A block as a component gets it: its kind, its title in words, the endpoint's answer. */
/** `heading` when the block's title is the page's `<h1>` (no block on the page draws its own). */
export type Block = { kind: string; title: string; data: unknown; heading?: boolean };
export type BlockProps = { block: Block };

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

export function Frame(props: { block: Block; renderer: string; children: JSX.Element }): JSX.Element {
    return (
        <section class={`block block-${props.renderer}`} data-kind={props.block.kind}>
            <Show when={props.block.title}>{props.block.heading ? <h1 class="block-title">{props.block.title}</h1> : <h2 class="block-title">{props.block.title}</h2>}</Show>
            {props.children}
        </section>
    );
}

export function Avatar(props: { p: { avatar?: string | null } }): JSX.Element {
    return (
        <Show when={props.p.avatar}>
            <img class="avatar" src={`${props.p.avatar}?size=thumb`} alt="" width="40" height="40" />
        </Show>
    );
}

export function Byline(props: { p: Profile | null | undefined; at: string | null | undefined; href?: string | null }): JSX.Element {
    const when = () => (
        <time datetime={props.at ?? ''}>{day(props.at ?? '')}</time>
    );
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
    return (
        <Show when={mediaSrc(props.m, 'large')}>
            <img src={mediaSrc(props.m, 'large')} alt={props.alt} loading="lazy" />
        </Show>
    );
}

/** An item's title in a list: one level under the block's title, so <h2> where that is the page's <h1>. */
export const ItemHeading = (props: { top?: boolean; children: JSX.Element }): JSX.Element => (props.top ? <h2>{props.children}</h2> : <h3>{props.children}</h3>);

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
