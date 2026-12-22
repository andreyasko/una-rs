/**
 * An item's page asked for before its link is pressed: when the pointer
 * rests on a link to one, or goes down on it, so the page is on its way, or
 * here, by the time the click arrives. Only an item's page this tab doesn't
 * hold, one at a time, and what is asked for and not opened is dropped: it is
 * never kept as a page the member has seen (`keepPage` is for a page drawn),
 * and asking for it marks nothing read (member/seen.ts does, once it is
 * shown).
 */
import { get, type ResolvedPage } from '../app/api';
import { offline } from '../app/kept';
import { resolveAt } from '../app/page-at';
import { itemAt } from './model';
import { pageAt } from './store';

/** How long the pointer rests on a link before its page is asked for: passing over a list asks for nothing. */
const REST_MS = 65;
/** How long an answer is worth opening: past it, it is asked for again. */
const FRESH_MS = 10_000;

export const askPage = (path: string, signal?: AbortSignal): Promise<ResolvedPage> => get<ResolvedPage>(`/layout/resolve?platform=web&path=${encodeURIComponent(path)}`, signal);

type Ahead = { path: string; at: number; answer: Promise<ResolvedPage>; stop: AbortController; done: boolean };
let ahead: Ahead | null = null;
let resting: { link: Element; timer: ReturnType<typeof setTimeout> } | null = null;

/** The answer on its way, or here, for `path`; taken once. */
export function takeAhead(path: string): Promise<ResolvedPage> | undefined {
    const it = ahead;
    if (!it || it.path !== path) return undefined;
    ahead = null;
    return performance.now() - it.at < FRESH_MS ? it.answer : undefined;
}

/** Drops what was asked for: the viewer changed, or the pointer left before it came. */
export function dropAhead(): void {
    if (ahead && !ahead.done) ahead.stop.abort();
    ahead = null;
}

/** The page `a` leads to, when it is one to ask for early. */
function early(a: HTMLAnchorElement): string | null {
    if (a.origin !== location.origin || a.target || !a.closest('main') || a.pathname === location.pathname || !itemAt(a.pathname)) return null;
    const path = resolveAt(a.pathname, a.search);
    return pageAt(path) || offline() || (navigator as { connection?: { saveData?: boolean } }).connection?.saveData ? null : path;
}

function ask(a: HTMLAnchorElement): void {
    const path = early(a);
    if (!path || (ahead?.path === path && performance.now() - ahead.at < FRESH_MS)) return;
    dropAhead();
    const stop = new AbortController();
    const it: Ahead = { path, at: performance.now(), answer: askPage(path, stop.signal), stop, done: false };
    ahead = it;
    // A refusal is the opened page's to show: here it only leaves nothing to take, so the press asks again.
    it.answer.then(
        () => void (it.done = true),
        () => void (ahead === it && (ahead = null)),
    );
}

const linkOf = (e: Event) => (e.target instanceof Element ? e.target.closest<HTMLAnchorElement>('a[href]') : null);

function leave(): void {
    if (!resting) return;
    clearTimeout(resting.timer);
    resting = null;
    if (ahead && !ahead.done) dropAhead();
}

if (typeof document !== 'undefined') {
    document.addEventListener(
        'pointerover',
        (e) => {
            const a = linkOf(e);
            if (resting && resting.link === a) return;
            leave();
            if (a && e.pointerType === 'mouse' && early(a)) resting = { link: a, timer: setTimeout(() => ask(a), REST_MS) };
        },
        { passive: true },
    );
    document.addEventListener(
        'pointerdown',
        (e) => {
            const a = e.button === 0 && !e.metaKey && !e.ctrlKey && !e.shiftKey ? linkOf(e) : null;
            if (a) ask(a);
        },
        { passive: true },
    );
    // A touch that became a scroll.
    document.addEventListener('pointercancel', () => ahead && !ahead.done && dropAhead(), { passive: true });
}
