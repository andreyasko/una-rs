/**
 * The next page of a list block, read from the endpoint the block was read from with the cursor added. A chunk of
 * its own, loaded with the first "Show more" (controls.tsx), so the list's own chunk carries no request code.
 */
import { get } from '../app/api';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';

export async function morePage<T>(endpoint: string | null | undefined, cursor: string): Promise<{ items: T[]; next_cursor?: string | null } | null> {
    if (!endpoint?.startsWith('/api/v1/')) return null;
    const url = new URL(endpoint.slice('/api/v1'.length), 'http://local');
    url.searchParams.set('cursor', cursor);
    try {
        return await get<{ items: T[]; next_cursor?: string | null }>(`${url.pathname}${url.search}`);
    } catch (e) {
        notify({ title: problemText(e), kind: 'error' });
        return null;
    }
}
