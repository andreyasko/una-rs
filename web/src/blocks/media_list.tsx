import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { CardList, type CardOf } from '../lists/card-list';
import { formatDuration, type BlockProps } from './parts';

const MEDIA: CardOf<Schemas['Page_FileItem']['items'][number]> = {
    renderer: 'media_list',
    class: 'media-item',
    kind: (f) => f.kind,
    picture: (f) => f.media,
    glyph: (f) => (f.kind === 'video' ? 'play' : f.kind === 'file' ? 'clip' : 'imgs'),
    text: (f) => f.excerpt,
    at: (f) => f.published_at ?? f.created_at,
    badge: (f) => <Show when={f().kind === 'video' && formatDuration(f().media?.duration_ms)}>{(d) => <span class="u-duration-badge">{d()}</span>}</Show>,
};

export function MediaList(props: BlockProps): JSX.Element {
    return <CardList {...props} of={MEDIA} />;
}
