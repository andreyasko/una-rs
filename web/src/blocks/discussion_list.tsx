/** The `discussion_list` block, the twin of crates/una-web/templates/blocks/discussion_list.html: discussions as cards. */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { Byline, Frame, ItemHeading, itemHref, type BlockProps } from './parts';

export function DiscussionList(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['Page_Discussion'];
    return (
        <Frame block={props.block} renderer="discussion_list">
            <ul class="cards">
                <For each={d().items}>
                    {(x) => (
                        <li>
                            <article class="item discussion" data-id={x.id}>
                                <ItemHeading top={props.block.heading}>
                                    <a href={itemHref('discussion', x.id)}>{x.title}</a>
                                </ItemHeading>
                                <Show when={x.excerpt}>
                                    <p class="text">{x.excerpt}</p>
                                </Show>
                                <Byline p={x.author} at={x.created_at} />
                            </article>
                        </li>
                    )}
                </For>
            </ul>
        </Frame>
    );
}
