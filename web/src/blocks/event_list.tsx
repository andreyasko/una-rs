import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { CardGlyph } from '../cards/glyphs';
import { CardList, type CardOf } from '../lists/card-list';
import type { BlockProps } from './parts';
import { dayIn } from './when';

const EVENT: CardOf<Schemas['Page_Event']['items'][number]> = {
    renderer: 'event_list',
    class: 'event',
    kind: () => 'event',
    picture: (e) => e.cover,
    glyph: () => 'cal',
    text: (e) => e.summary,
    meta: (e) => (
        <div class="content-card-meta">
            <span class="content-card-stat">
                <CardGlyph name="cal" size={16} />
                <time datetime={e().starts_at}>{dayIn(e().starts_at, e().timezone)}</time>
            </span>
            <Show when={e().location}>
                {(place) => (
                    <span class="content-card-stat">
                        <CardGlyph name="map" size={16} />
                        <span>{place()}</span>
                    </span>
                )}
            </Show>
        </div>
    ),
    // An event says who is coming, and nothing of its comments.
    end: (e) => (
        <Show when={e().going_count > 0}>
            <span class="content-card-stat">
                <CardGlyph name="users" size={16} />
                <span class="num">{e().going_count}</span>
            </span>
        </Show>
    ),
};

export function EventList(props: BlockProps): JSX.Element {
    return <CardList {...props} of={EVENT} />;
}
