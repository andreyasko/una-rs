/** The `profiles` block, the twin of crates/una-web/templates/blocks/profiles.html: people, organizations or groups as links. */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { Avatar, Frame, profileHref, type BlockProps } from './parts';

export function Profiles(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['Page_ProfileRow'] | Schemas['Page_Group'];
    return (
        <Frame block={props.block} renderer="profiles">
            <ul class="people">
                <For each={d().items as { id: string; kind?: string; display_name: string; handle?: string | null; avatar?: string | null }[]}>
                    {(p) => (
                        <li>
                            <a href={props.block.kind === 'groups.list' ? `/groups/${p.id}` : profileHref(p)}>
                                <Avatar p={p} />
                                <span class="name">{p.display_name}</span>
                            </a>
                            <Show when={p.handle}>
                                <span class="handle">@{p.handle}</span>
                            </Show>
                        </li>
                    )}
                </For>
            </ul>
        </Frame>
    );
}
