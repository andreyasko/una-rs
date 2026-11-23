/**
 * An item as a member sees it: the card guests see (blocks/parts.tsx), with
 * the bar of what the viewer may do under it, its text edited in place
 * (feed posts, the kind whose edit takes the text alone), and its leaving
 * when deleted: every open list drops it (bus.ts), and on its own page a
 * line says it is gone.
 *
 * `MemberItemBar` is the bar alone, for a block that draws its own item (a
 * post's or a discussion's page).
 */
import { createSignal, For, lazy, Loading, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { patient } from '../app/chunks';
import { t } from '../app/i18n';
import { activeProfile } from '../app/session';
import { Byline, Image, itemHref } from '../blocks/parts';
import * as api from './api';
import { ItemBar } from './actions';
import { know, tell } from './bus';
import './social.css';

const Composer = lazy(patient(() => import('../compose/composer').then((m) => ({ default: m.Composer }))));

function Deleted(): JSX.Element {
    return (
        <p class="muted" role="status" tabindex="-1" data-ui="item-deleted" ref={(el: HTMLElement) => queueMicrotask(() => el.focus())}>
            {t('web.social.deleted.item')} <a href="/">{t('web.not_found.home')}</a>
        </p>
    );
}

export function MemberActivity(props: {
    a: api.Activity;
    /** On the item's own page: its comments are below it, and deleted, a line stands in its place. */
    standalone?: boolean;
}): JSX.Element {
    // What this card's own writes made of it (an edit), until the page hands it another.
    const [mine, setMine] = createSignal<{ of: api.Activity; now: api.Activity } | null>(null);
    const a = () => (mine()?.of === props.a ? mine()!.now : props.a);
    const o = () => a().object;
    const [editing, setEditing] = createSignal(false);
    const [deleted, setDeleted] = createSignal(false);
    const href = () => itemHref(o().kind, o().id);
    know(props.a.object.id, { id: props.a.id, version: props.a.version });
    let card: HTMLElement | undefined;
    const toMenu = () => queueMicrotask(() => card?.querySelector<HTMLElement>('[data-ui="menu-trigger"]')?.focus());

    return (
        <Show when={!deleted()} fallback={<Deleted />}>
            <article class="item activity" data-id={a().id} data-item={o().id} data-ui="member-item" ref={(el: HTMLElement) => (card = el)}>
                <Byline p={o().author ?? a().actor} at={o().published_at ?? a().created_at} href={href()} />
                <Show when={o().card.title}>
                    <h3>
                        <a href={href()}>{o().card.title}</a>
                    </h3>
                </Show>
                <Show
                    when={editing()}
                    fallback={
                        <Show
                            when={o().card.body_html}
                            fallback={
                                <Show when={o().card.text}>
                                    <p class="text">{o().card.text}</p>
                                </Show>
                            }
                        >
                            <div class="body" data-ui="item-body" innerHTML={o().card.body_html ?? ''} />
                        </Show>
                    }
                >
                    <Loading>
                        <Composer
                            edit={{ item: o().id, html: o().card.body_html ?? '' }}
                            open
                            onDone={(now) => {
                                setMine({ of: props.a, now });
                                setEditing(false);
                                toMenu();
                            }}
                            onCancel={() => {
                                setEditing(false);
                                toMenu();
                            }}
                        />
                    </Loading>
                </Show>
                <Show when={o().media.length}>
                    <div class="media">
                        <For each={o().media}>{(m) => <Image m={m} alt="" />}</For>
                    </div>
                </Show>
                <Show when={o().viewer}>
                    {(viewer) => (
                        <ItemBar
                            id={o().id}
                            what="item"
                            viewer={viewer()}
                            stats={o().stats}
                            activity={a().viewer ? { id: a().id, reposted: a().viewer!.reposted, can_repost: a().viewer!.can_repost } : null}
                            favorites
                            own={!!o().author && o().author!.id === activeProfile()?.id}
                            commentsHref={props.standalone ? '#comments' : `${href()}#comments`}
                            onEdit={o().kind === 'feed_post' ? () => setEditing(true) : undefined}
                            remove={api.deletable(o().kind) ? () => api.deleteItem(o().kind, o().id) : undefined}
                            onRemoved={() => {
                                if (props.standalone) setDeleted(true);
                                tell({ type: 'deleted', item: o().id });
                            }}
                        />
                    )}
                </Show>
            </article>
        </Show>
    );
}

/** The bar for an item a block draws itself. */
export function MemberItemBar(props: {
    id: string;
    kind: string;
    viewer: api.ItemViewer;
    stats?: { comments?: number; reactions?: number };
    author?: string | null;
    votes?: boolean;
}): JSX.Element {
    const [deleted, setDeleted] = createSignal(false);
    return (
        <Show when={!deleted()} fallback={<Deleted />}>
            <ItemBar
                id={props.id}
                what="item"
                viewer={props.viewer}
                stats={props.stats}
                votes={props.votes}
                favorites
                own={!!props.author && props.author === activeProfile()?.id}
                commentsHref="#comments"
                remove={api.deletable(props.kind) ? () => api.deleteItem(props.kind, props.id) : undefined}
                onRemoved={() => {
                    setDeleted(true);
                    tell({ type: 'deleted', item: props.id });
                }}
            />
        </Show>
    );
}
