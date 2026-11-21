/** The comments component without its bylines: test-blocks.mjs proves the guardrail fails for it. */
import { For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../../../src/app/api';
import { Frame, type BlockProps } from '../../../src/blocks/parts';

export function Comments(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['Page_Comment'];
    return (
        <Frame block={props.block} renderer="comments">
            <ol class="comments">
                <For each={d().items}>
                    {(c) => (
                        <li id={`comment-${c.id}`}>
                            <p class="text">{c.body}</p>
                        </li>
                    )}
                </For>
            </ol>
        </Frame>
    );
}
