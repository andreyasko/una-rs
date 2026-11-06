/**
 * The header search box on una-rs: suggestions from `/search/profiles` and
 * `/search/content`, shaped as UNA's live search results so NEO's
 * `UnitSearchResultsSmall` draws them, and the search page for the words.
 */
import { getPath, imageUrl, paths, profileProps, type Page, type Schema } from './client';

/** What each kind of item is called beside a search result. */
export const KIND_LABELS: Record<string, string> = {
    post: 'Post',
    discussion: 'Discussion',
    feed_post: 'Feed post',
    photo: 'Photo',
    video: 'Video',
    file: 'File',
    album: 'Album',
    event: 'Event',
};

/** Suggestions of each kind under the box. */
const SUGGESTIONS = 5;

/** One suggestion as UNA's live search sends it. */
export type Suggestion = {
    title: string;
    text: string;
    url: string;
    module_title: string;
    author_data?: ReturnType<typeof profileProps>;
    image?: { src: string };
};

/** Where a search for `words` is shown in full. */
export function searchPagePath(words: string): string {
    const q = words.trim();
    return q ? `/search?${new URLSearchParams({ q })}` : '/search';
}

/** People first, then content, for `words` (at least two characters). */
export async function searchSuggestions(
    words: string,
    labels: { people: string; kinds: Record<string, string> },
    signal?: AbortSignal,
): Promise<Suggestion[]> {
    const q = new URLSearchParams({ q: words.trim() });
    const [people, hits] = await Promise.all([
        getPath<Schema<'Profile'>[]>(`/api/v1/search/profiles?${q}`, signal),
        getPath<Page<Schema<'Hit'>>>(`/api/v1/search/content?${q}&limit=${SUGGESTIONS}`, signal),
    ]);
    const found: Suggestion[] = people.slice(0, SUGGESTIONS).map((p) => {
        const author = profileProps(p);
        return {
            title: p.display_name,
            text: p.handle ? `@${p.handle}` : '',
            url: paths.profile(p.id),
            module_title: labels.people,
            author_data: author,
            ...(p.avatar ? { image: { src: imageUrl(p.avatar, 'thumb') } } : {}),
        };
    });
    for (const hit of hits.items) {
        const url = paths.item(hit.kind, hit.id);
        if (!url) continue;
        found.push({
            title: hit.card.title ?? '',
            text: hit.card.text,
            url,
            module_title: labels.kinds[hit.kind] ?? '',
            ...(hit.author ? { author_data: profileProps(hit.author) } : {}),
        });
    }
    return found;
}
