import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { CardGlyph } from '../cards/glyphs';
import { CardList, type CardOf } from '../lists/card-list';
import type { BlockProps } from './parts';

const ALBUM: CardOf<Schemas['Page_Album']['items'][number]> = {
    renderer: 'album_list',
    class: 'album',
    kind: () => 'album',
    picture: (a) => a.preview?.[0],
    glyph: () => 'imgs',
    text: (a) => a.excerpt,
    at: (a) => a.published_at ?? a.created_at,
    badge: (a) => (
        <Show when={a().stats && a().stats.items > 0}>
            <span class="u-duration-badge">
                <CardGlyph name="imgs" size={16} />
                <span class="num">{a().stats.items}</span>
            </span>
        </Show>
    ),
};

export function AlbumList(props: BlockProps): JSX.Element {
    return <CardList {...props} of={ALBUM} />;
}
