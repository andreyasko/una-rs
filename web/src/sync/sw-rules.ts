/**
 * The service worker's rules (sync/sw.ts, docs/web-offline.md, "The service worker"), pure, so scripts/test-sync.mjs
 * runs them in Node: which requests it answers, what it may keep, and which pages it draws from the kept shell when
 * the network doesn't answer.
 *
 * It keeps the app's own files alone, the same for every visitor: the bare shell (`/app-shell`, fetched without
 * cookies, refused if it carries anyone's answers), the build's hashed files and the sync worker's script. Never a
 * page as the network answered it (a member's shell carries their first answers), never the API: what is anyone's
 * lives in their account's store, on OPFS, which the sync worker opens.
 */
import { answers } from '../app/gate';

export const CACHE_PREFIX = 'una-app-';
/** The bare shell, at its one path (crates/una-web's `APP_SHELL`). */
export const SHELL = '/app-shell';
/** The sync worker's script, at its one path; its answer carries the policy that lets it compile the core. */
export const WORKER = '/sync-worker.js';
/**
 * The pages a member may open with no network: those the store keeps (the home, the notifications, the inbox),
 * where the gate answers them too. Never the app's own pages (sign-in, Studio), nor settings, security and
 * confirmation among them: a page that must be the server's now is the network's or nothing.
 */
export const OFFLINE_PAGES: readonly string[] = ['/', '/notifications', '/messages'];
/**
 * And, since stage 5.4, the pages the store keeps as views (docs/web-offline.md, "Pages from the store"): an item's,
 * a profile's or a group's (`/<segment>/<id>`, an id of digits) and a conversation (`/messages/<id>`). Never a path
 * of the app's own pages, whose second segment is a word.
 */
const KEPT_PAGE = /^\/(?!settings\/|studio\/|sign-in\/|confirm\/)[a-z][a-z-]*\/\d{1,20}\/?$/;
/** The server's own paths (crates/una-web's `SERVER_PATHS`): never answered here. */
const SERVER = ['/api', '/docs', '/healthz', '/readyz'];

/** What a request is to the service worker: a page, a hashed file, the sync worker's script, or none of its own. */
export type Plan = 'page' | 'asset' | 'worker' | null;

export function plan(request: { method: string; mode: string; url: string }, origin: string): Plan {
    if (request.method !== 'GET') return null;
    let url: URL;
    try {
        url = new URL(request.url);
    } catch {
        return null;
    }
    if (url.origin !== origin) return null;
    const path = url.pathname;
    if (SERVER.some((p) => path === p || path.startsWith(`${p}/`))) return null;
    if (request.mode === 'navigate') return 'page';
    if (path === WORKER && !url.search) return 'worker';
    // A hashed file, by its one name: `/assets/<name>`, no query, no deeper path.
    if (/^\/assets\/[^/]+$/.test(path) && !url.search) return 'asset';
    return null;
}

/** The pages the shell's gate answers for members (`una-web`), or null when it carries none. */
export function gateRoutes(shell: string): string[] | null {
    const open = '<script type="application/json" id="una-web">';
    const start = shell.indexOf(open);
    if (start < 0) return null;
    const end = shell.indexOf('</script>', start);
    if (end < 0) return null;
    try {
        const data = JSON.parse(shell.slice(start + open.length, end)) as { member_routes?: unknown };
        return Array.isArray(data.member_routes) ? data.member_routes.filter((r): r is string => typeof r === 'string') : null;
    } catch {
        return null;
    }
}

/** Whether a page the network didn't answer is drawn from the kept shell: one of `OFFLINE_PAGES` its gate answers. */
export function offlinePage(path: string, shell: string): boolean {
    if (!answers(OFFLINE_PAGES, path) && !KEPT_PAGE.test(path)) return false;
    const routes = gateRoutes(shell);
    return routes !== null && answers(routes, path);
}

type Answer = { status: number; type: string; headers: { get(name: string): string | null } };

/** Whether an answer may be kept: a whole `200` from this origin that no one marked as theirs alone. */
export function cacheable(answer: Answer): boolean {
    const cache = answer.headers.get('cache-control') ?? '';
    return answer.status === 200 && answer.type === 'basic' && !/\b(private|no-store)\b/i.test(cache);
}

/** Whether the shell's answer is the bare one: kept only if it carries nobody's answers (`una-first`, `una-page`). */
export function bareShell(answer: Answer, text: string): boolean {
    return cacheable(answer) && text.includes('id="una-web"') && !text.includes('id="una-first"') && !text.includes('id="una-page"');
}

/** The caches a worker of build `current` deletes as it takes over: every other build's. */
export const staleCaches = (names: readonly string[], current: string): string[] => names.filter((n) => n.startsWith(CACHE_PREFIX) && n !== current);
