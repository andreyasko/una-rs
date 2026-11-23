/** The `comments` block, the twin of crates/una-web/templates/blocks/comments.html: comments on an item, oldest first, as plain text. */
import { For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { Byline, Frame, type BlockProps } from './parts';

export function Comments(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['Page_Comment'];
    return (
        <Frame block={props.block} renderer="comments">
            <ol class="comments">
                <For each={d().items}>
                    {(c) => (
                        <li id={`comment-${c.id}`}>
                            <Byline p={c.author} at={c.created_at} />
                            <p class="text">{c.body}</p>
                        </li>
                    )}
                </For>
            </ol>
        </Frame>
    );
}
