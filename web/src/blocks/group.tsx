/** The `group` block, the twin of crates/una-web/templates/blocks/group.html: a group's header. */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { Frame, type BlockProps } from './parts';

export function Group(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['Group'];
    return (
        <Frame block={props.block} renderer="group">
            <header class="profile-header group" data-id={d().id}>
                <h1>{d().display_name}</h1>
                <Show when={d().handle}>
                    <p class="handle">@{d().handle}</p>
                </Show>
                <Show when={d().about}>
                    <p class="about">{d().about}</p>
                </Show>
            </header>
        </Frame>
    );
}
