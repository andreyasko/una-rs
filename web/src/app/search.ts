/**
 * una-rs's search (`GET /search/profiles`, `GET /search/content`). `q` is 2
 * to 200 characters (una-search's `query_text`); fewer answer `422
 * invalid_length`, so a search field sends nothing until it has
 * `SEARCH_MIN_LENGTH` and says what to type instead.
 */
import { get, type Profile } from './api';

export const SEARCH_MIN_LENGTH = 2;

/** People whose name or handle matches `q`, for a combobox's options. */
export async function people(q: string, signal: AbortSignal): Promise<{ value: string; label: string; hint?: string }[]> {
    const found = await get<Profile[]>(`/search/profiles?q=${encodeURIComponent(q)}`, signal);
    return found.map((p) => ({ value: p.id, label: p.display_name, hint: p.handle ? '@' + p.handle : undefined }));
}
