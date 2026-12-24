import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { CardList, type CardOf } from '../lists/card-list';
import type { BlockProps } from './parts';

const POST: CardOf<Schemas['Page_Post']['items'][number]> = {
    renderer: 'post_list',
    class: 'post',
    kind: () => 'post',
    picture: (p) => p.cover,
    glyph: () => 'msg',
    text: (p) => p.summary,
    at: (p) => p.published_at ?? p.created_at,
    meta: (p) => (
        <Show when={p().category}>
            {(cat) => (
                <div class="content-card-meta">
                    <span class="u-pill">{cat().name}</span>
                </div>
            )}
        </Show>
    ),
};

export function PostList(props: BlockProps): JSX.Element {
    return <CardList {...props} of={POST} />;
}
