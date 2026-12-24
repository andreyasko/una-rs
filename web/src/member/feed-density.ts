/**
 * How a reader has a page's main feed drawn (member/feed.tsx): as cards, or as the rows of a list (`compact`, the
 * value UNA keeps under `bx-tl-feed-unit`, `'compact' | 'default'`), the same in every tab; and the picture a row shows.
 * A side column's feed is always its narrow rows, and the app-wide density (app/theme.ts) is another thing.
 */
import { createSignal } from 'solid-js';
import { recall, remember } from '../app/storage';
import { mediaUrl, safeUrl, type Shown } from './model';

export type FeedDensity = 'full' | 'compact';
export const FEED_DENSITY_KEY = 'bx-tl-feed-unit';

export function readFeedDensity(): FeedDensity {
    return recall(FEED_DENSITY_KEY) === 'compact' ? 'compact' : 'full';
}

const [feedDensity, setFeedDensitySignal] = createSignal<FeedDensity>(readFeedDensity());
export { feedDensity };

export function setFeedDensity(next: FeedDensity) {
    setFeedDensitySignal(next);
    remember(FEED_DENSITY_KEY, next === 'compact' ? 'compact' : 'default');
}

export function syncFeedDensityFromStorage() {
    setFeedDensitySignal(readFeedDensity());
}

if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
    window.addEventListener('storage', (e) => {
        if (e.key === null || e.key === FEED_DENSITY_KEY) syncFeedDensityFromStorage();
    });
}

/** A row's picture: the first image, a video's poster, or a link's preview image. */
export function compactThumb(shown: Shown): string | null {
    for (const m of shown.media) {
        if (m.kind === 'image') {
            const url = mediaUrl(m, 'thumb') || mediaUrl(m, 'medium') || mediaUrl(m, 'large');
            if (url) return url;
        } else if (m.kind === 'video') {
            const poster = mediaUrl(m, 'poster');
            if (poster) return poster;
        }
    }
    for (const l of shown.links) {
        if (safeUrl(l.url) && l.image?.path) return l.image.path;
    }
    return null;
}
