/**
 * Which writes go through the outbox (docs/web-offline.md, "The outbox"): the ones a member makes most and that
 * make sense made offline, each by its method and path. The tab asks before it queues one (app/send.ts's `queue`),
 * and the worker asks again before it keeps one, so a tab of another build can't queue anything else. Everything
 * else is sent at once or not at all, and says so offline.
 *
 * - A post (`POST /feed-posts`): its words, a poll, and files already uploaded; an upload itself needs the network.
 * - A comment or a reply (`POST /content/{id}/comments`).
 * - A reaction (`PUT` or `DELETE /content/{id}/reaction`), one slot an item: a later press replaces an unsent one.
 * - A message (`POST /conversations/{id}/messages`).
 * - Notifications marked read by their ids (`POST /notifications/read` with `ids`): "all" would mark ones the member
 *   never saw by the time it is sent.
 * - Following and unfollowing (`POST` or `DELETE /profiles/{id}/follow`), one slot a profile.
 *
 * None of these asks for a recent confirmation (`confirmation_required`), and none is sent without a key.
 */

/** A write the outbox takes: its slot, if a later one replaces it while it waits. */
export type Queueable = { kind: WriteKind; slot: string | null; target: string | null };
export type WriteKind = 'post' | 'comment' | 'reaction' | 'message' | 'read' | 'follow';

const ID = '[0-9A-Za-z_-]{1,64}';
const RULES: { kind: WriteKind; methods: string[]; path: RegExp; slot?: (target: string) => string }[] = [
    { kind: 'post', methods: ['POST'], path: /^\/feed-posts$/ },
    { kind: 'comment', methods: ['POST'], path: new RegExp(`^/content/(${ID})/comments$`) },
    { kind: 'reaction', methods: ['PUT', 'DELETE'], path: new RegExp(`^/content/(${ID})/reaction$`), slot: (t) => `reaction:${t}` },
    { kind: 'message', methods: ['POST'], path: new RegExp(`^/conversations/(${ID})/messages$`) },
    { kind: 'read', methods: ['POST'], path: /^\/notifications\/read$/ },
    { kind: 'follow', methods: ['POST', 'DELETE'], path: new RegExp(`^/profiles/(${ID})/follow$`), slot: (t) => `follow:${t}` },
];

/** Whether `method path` with `body` (its JSON text) goes through the outbox, and how; null when it doesn't. */
export function queueable(method: string, path: string, body: string | undefined): Queueable | null {
    for (const rule of RULES) {
        if (!rule.methods.includes(method)) continue;
        const m = rule.path.exec(path);
        if (!m) continue;
        const target = m[1] ?? null;
        if (rule.kind === 'read' && !hasIds(body)) return null;
        return { kind: rule.kind, slot: rule.slot && target ? rule.slot(target) : null, target };
    }
    return null;
}

function hasIds(body: string | undefined): boolean {
    try {
        const ids = (JSON.parse(body ?? 'null') as { ids?: unknown } | null)?.ids;
        return Array.isArray(ids) && ids.length > 0 && ids.length <= 500 && ids.every((id) => typeof id === 'string');
    } catch {
        return false;
    }
}
