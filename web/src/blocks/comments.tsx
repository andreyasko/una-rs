/**
 * The `comments` block, the twin of crates/una-web/templates/blocks/comments.html: comments on an item, oldest
 * first, as plain text. A member gets the thread they can write in (src/social/thread.tsx), started from the same page.
 */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { ForMember, Thread } from '../social/mount';
import { Byline, Frame, type BlockProps } from './parts';

/** The item a comments block is about, from its endpoint (`/api/v1/content/{id}/comments`). */
const target = (endpoint: string | null | undefined) => /\/content\/([^/]+)\/comments/.exec(endpoint ?? '')?.[1] ?? null;

export function Comments(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['Page_Comment'];
    const guests = () => (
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
    );
    return (
        <Frame block={props.block} renderer="comments">
            <ForMember member={() => <Show when={target(props.block.endpoint) ?? d().items[0]?.target_id} fallback={guests()}>{(id) => <Thread target={id()} first={d()} title={props.block.title} />}</Show>}>
                {guests()}
            </ForMember>
        </Frame>
    );
}
