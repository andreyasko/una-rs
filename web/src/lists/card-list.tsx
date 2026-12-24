/**
 * A content list as cards (posts, photos, videos, files, albums, events): its views bar, the grid, the cards' menu,
 * the next page and what it says when it is empty. A block gives what its cards differ by (`CardOf`); the twins are
 * the templates of crates/una-web/templates/blocks, whose cards share the `card_media`, `card_foot` and
 * `card_comments` macros.
 *
 * The whole card opens the item (the title's link covers it, blocks.css); its author and its comments are links of
 * their own above that.
 */
import { For, Show, untrack } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { t } from '../app/i18n';
import { CardAvatar, day, Frame, ItemHeading, itemHref, mediaSrc, profileHref, type BlockProps } from '../blocks/parts';
import { CardGlyph, type CardGlyphName } from '../cards/glyphs';
import type { ContentRow } from '../rows/content-menu';
import { ListBar } from './bar';
import { useMore } from './controls';
import { ListEmpty } from './empty';
import { useRowMenu } from './row-menu';

/** What every card reads of its item. */
export type CardItem = ContentRow & { author?: Schemas['Profile'] | null; stats?: { comments?: number } | null };

/** What the cards of one kind differ by. Each part takes the item as an accessor, so a card changes in place. */
export type CardOf<T extends CardItem> = {
    /** The block's renderer (`post_list`), and the card's own classes (`post`). */
    renderer: string;
    class: string;
    kind: (x: T) => string;
    picture: (x: T) => Schemas['Media'] | null | undefined;
    /** The picture keeps the shape it was uploaded in (blocks.css, `.own-shape`), as a group's cover does; else it is 16:9. */
    own?: boolean;
    /** What stands for a picture the item doesn't have. */
    glyph: (x: T) => CardGlyphName;
    text: (x: T) => string | null | undefined;
    /** The day in the foot, beside the author. */
    at?: (x: T) => string | null | undefined;
    /** Over the picture's corner: how long, how many. */
    badge?: (x: () => T) => JSX.Element;
    /** Above the title. */
    meta?: (x: () => T) => JSX.Element;
    /** At the foot's end: the comments, unless the kind says something else there. */
    end?: (x: () => T) => JSX.Element;
};

function Card<T extends CardItem>(props: { x: T; of: CardOf<T>; top?: boolean; area: JSX.HTMLAttributes<HTMLElement> }): JSX.Element {
    const x = () => props.x;
    const href = () => itemHref(props.of.kind(x()), x().id);
    const size = () => (props.of.own ? props.of.picture(x()) : null);
    return (
        <article {...props.area} class={`item ${props.of.class} u-card content-card`} data-id={x().id} data-kind={props.of.kind(x())}>
            <a class={`content-card-media${props.of.own ? ' own-shape' : ''} u-media-well`} href={href()} tabindex="-1" aria-hidden="true">
                <Show
                    when={mediaSrc(props.of.picture(x()), 'medium')}
                    fallback={
                        <span class="content-card-thumb-empty" aria-hidden="true">
                            <CardGlyph name={props.of.glyph(x())} size={24} />
                        </span>
                    }
                >
                    {(src) => <img src={src()} width={size()?.width ?? undefined} height={size()?.height ?? undefined} alt="" loading="lazy" />}
                </Show>
                {props.of.badge?.(x)}
            </a>
            <div class="content-card-body">
                {props.of.meta?.(x)}
                <ItemHeading class="content-card-title" top={props.top}>
                    <a href={href()}>{x().title}</a>
                </ItemHeading>
                <Show when={props.of.text(x())}>{(text) => <p class="content-card-excerpt">{text()}</p>}</Show>
            </div>
            <div class="content-card-foot">
                <span class="content-card-author">
                    <Show when={x().author}>
                        {(a) => (
                            <>
                                <CardAvatar p={a()} />
                                <a class="author" href={profileHref(a())}>
                                    {a().display_name}
                                </a>
                            </>
                        )}
                    </Show>
                    <Show when={props.of.at?.(x())}>{(at) => <time datetime={at()}>{day(at())}</time>}</Show>
                </span>
                <Show when={props.of.end} fallback={<CardComments href={href()} count={x().stats?.comments ?? 0} />}>
                    {props.of.end?.(x)}
                </Show>
            </div>
        </article>
    );
}

/** The item's comments, as a discussion's row links its replies: their count, always, and the way to them. */
function CardComments(props: { href: string; count: number }): JSX.Element {
    return (
        <a class="button bordered mini pill" data-ui="card-comments" href={`${props.href}#comments`}>
            <CardGlyph name="msg" size={16} />
            <span class="visually-hidden">{t('web.thread.title')} </span>
            <span class="num">{props.count}</span>
        </a>
    );
}

export function CardList<T extends CardItem>(props: BlockProps & { of: CardOf<T> }): JSX.Element {
    const { items, count, busy, More } = useMore<T>(props);
    const of = untrack(() => props.of);
    let list: HTMLUListElement | undefined;
    const rows = useRowMenu<T>({
        root: () => list,
        rowSelector: '.content-card',
        linkSelector: '.content-card-title a',
        kind: of.kind,
        items,
        wanted: untrack(() => !props.block.compact),
    });
    return (
        <Frame block={props.block} renderer={of.renderer} surface="canvas" count={count()} empty={<ListEmpty {...props} />}>
            <ListBar {...props} />
            <ul class="card-grid" data-view={props.block.design?.view ?? undefined} aria-busy={busy() ? 'true' : undefined} ref={(el: HTMLUListElement) => (list = el)}>
                <For each={items()} keyed={(x) => x.id}>
                    {(x) => (
                        <li>
                            <rows.Row id={x().id} href={itemHref(of.kind(x()), x().id)} render={(area) => <Card<T> x={x()} of={of} top={props.block.heading} area={area} />} />
                        </li>
                    )}
                </For>
            </ul>
            <rows.Menu />
            <More />
        </Frame>
    );
}
