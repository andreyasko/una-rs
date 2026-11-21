/** The `profile` block, the twin of crates/una-web/templates/blocks/profile.html: a profile's header. */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { Frame, type BlockProps } from './parts';

export function Profile(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['Profile'];
    return (
        <Frame block={props.block} renderer="profile">
            <header class="profile-header" data-id={d().id}>
                <Show when={d().cover}>
                    <img class="cover" src={`${d().cover}?size=large`} alt="" />
                </Show>
                <Show when={d().avatar}>
                    <img class="avatar large" src={`${d().avatar}?size=medium`} alt="" width="96" height="96" />
                </Show>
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
