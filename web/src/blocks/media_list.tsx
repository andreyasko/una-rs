/** The `media_list` block, the twin of crates/una-web/templates/blocks/media_list.html: photos, videos or files as a grid of links. */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { Frame, itemHref, mediaSrc, type BlockProps } from './parts';

export function MediaList(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['Page_FileItem'];
    return (
        <Frame block={props.block} renderer="media_list">
            <ul class="media-grid">
                <For each={d().items}>
                    {(f) => (
                        <li>
                            <a href={itemHref(f.kind, f.id)}>
                                <Show when={mediaSrc(f.media, 'thumb')}>
                                    <img src={mediaSrc(f.media, 'thumb')} alt="" loading="lazy" />
                                </Show>
                                <span>{f.title}</span>
                            </a>
                        </li>
                    )}
                </For>
            </ul>
        </Frame>
    );
}
