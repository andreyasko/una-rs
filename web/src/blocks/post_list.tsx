/** The `post_list` block, the twin of crates/una-web/templates/blocks/post_list.html: posts as cards. */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { Byline, Frame, ItemHeading, itemHref, type BlockProps } from './parts';

export function PostList(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['Page_Post'];
    return (
        <Frame block={props.block} renderer="post_list">
            <ul class="cards">
                <For each={d().items}>
                    {(p) => (
                        <li>
                            <article class="item post" data-id={p.id}>
                                <ItemHeading top={props.block.heading}>
                                    <a href={itemHref('post', p.id)}>{p.title}</a>
                                </ItemHeading>
                                <Show when={p.summary}>
                                    <p class="text">{p.summary}</p>
                                </Show>
                                <Byline p={p.author} at={p.published_at ?? p.created_at} />
                            </article>
                        </li>
                    )}
                </For>
            </ul>
        </Frame>
    );
}
