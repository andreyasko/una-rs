/**
 * A POST to una-rs whose answer streams back as server-sent events (an
 * agent's chat), read on web and native alike: the browser's fetch and
 * Expo's both stream response bodies.
 */
import { unaAiChatStreamingFetch } from 'app/ui/molecules/ai-agent/fetch';
import { base, csrfToken } from './http';
import { authHeaders } from './session';

export type StreamResult = { status: number; body: unknown };

/**
 * Sends `body` and calls `onEvent` with each event's JSON data as it
 * arrives. A refusal (not 200) resolves with its problem document instead.
 */
export async function streamPost(path: string, body: unknown, onEvent: (event: any) => void, signal?: AbortSignal): Promise<StreamResult> {
    const headers: Record<string, string> = {
        accept: 'text/event-stream',
        'content-type': 'application/json',
        ...(await authHeaders()),
    };
    const csrf = csrfToken();
    if (csrf) headers['x-csrf-token'] = csrf;
    const response: Response = await unaAiChatStreamingFetch(base() + path, {
        method: 'POST',
        headers,
        body: JSON.stringify(body),
        credentials: 'include',
        signal,
    });
    if (response.status !== 200 || !response.body) {
        return { status: response.status, body: await response.json().catch(() => null) };
    }
    const reader = response.body.getReader();
    const decoder = new TextDecoder();
    let pending = '';
    for (;;) {
        const { value, done } = await reader.read();
        if (done) break;
        pending += decoder.decode(value, { stream: true });
        let end: number;
        while ((end = pending.search(/\r?\n\r?\n/)) >= 0) {
            const raw = pending.slice(0, end);
            pending = pending.slice(end).replace(/^\r?\n\r?\n/, '');
            const data = raw
                .split(/\r?\n/)
                .filter((line) => line.startsWith('data:'))
                .map((line) => line.slice(5).replace(/^ /, ''))
                .join('\n');
            if (!data) continue;
            try {
                onEvent(JSON.parse(data));
            } catch {
                // Keep-alive comments and the like carry no JSON.
            }
        }
    }
    return { status: 200, body: null };
}
