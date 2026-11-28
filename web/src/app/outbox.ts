/**
 * The outbox as a tab sees it (docs/web-offline.md, "The outbox"): every write the member made that isn't sent yet,
 * in every tab of the browser, from the sync worker's store, which keeps them across a reload, a closed tab and a
 * page opened offline. Pages draw them where they belong (a post at the top of the home, a comment under its item,
 * a message in its conversation, a reaction counted) and put the server's version in their place when it comes
 * (`onAnswer`). Where no worker runs, the writes this tab made are kept here, in memory, and sent by the page
 * (app/send.ts), so pages draw them the one way.
 *
 * Writes are made with `queue` in app/send.ts; this module only keeps what is known of them.
 */
import { createSignal } from 'solid-js';
import type { Answer, OutWrite, ToTabs, Waiting } from '../sync/protocol';
import { queueable, type WriteKind } from '../sync/writes';
import { entriesOf, parse, unsent, type Entry } from './outbox-model';
import type { Shared } from './shared';

export { entriesOf, stateOf, unsent, type Entry, type EntryState } from './outbox-model';

let link: Shared | null = null;
let fromWorker: Entry[] = [];
let local: Entry[] = [];
const [entries, setEntriesSignal] = createSignal<Entry[]>([]);
const [waiting, setWaiting] = createSignal<Waiting>(null);
export { entries, waiting };

const watchers = new Set<() => void>();
let line = false;
const show = () => {
    setEntriesSignal([...fromWorker, ...local]);
    for (const w of [...watchers]) w();
    // The line at the foot of the window (outbox-line.tsx), loaded the first time there is a write to speak of.
    if (!line && (fromWorker.length || local.length)) {
        line = true;
        void import('./outbox-line').then((m) => m.mount()).catch(() => (line = false));
    }
};

/**
 * Notes, for the sign-in page, that this browser holds writes waiting for someone to sign in again: no content, no
 * count, no account (whoever opens the page sees it). Dropped when none wait, and by a sign-out (app/local.ts).
 */
export const NOTE = 'una.outbox';
function note(waitingWrites: boolean) {
    try {
        if (waitingWrites) localStorage.setItem(NOTE, '1');
        else localStorage.removeItem(NOTE);
    } catch {
        // Only said.
    }
}
/** Runs `look` after every change to the entries, outside Solid's graph (app/send.ts follows a write); returns how to stop. */
export function watchEntries(look: () => void): () => void {
    watchers.add(look);
    return () => void watchers.delete(look);
}

type Listener = (answer: { key: string; status: number; data: unknown; text: string }) => void;
const listeners = new Set<Listener>();
/** Answers of the last minute, by key: a page that starts watching a write after it was answered still hears it. */
const recent = new Map<string, { answer: Answer; at: number }>();

/** Hears every answer to a queued write (accepted: the server's version; refused: the problem); returns how to stop. */
export function onAnswer(listener: Listener): () => void {
    listeners.add(listener);
    return () => void listeners.delete(listener);
}

/** The answer a write was given in the last minute, if any. */
export function answered(key: string): Answer | null {
    const r = recent.get(key);
    return r && Date.now() - r.at < 60_000 ? r.answer : null;
}

/** Tells the pages an answer came, before the entry goes from what they draw: one draw, not two. */
export function hear(answer: Answer) {
    recent.set(answer.key, { answer, at: Date.now() });
    for (const [k, r] of recent) if (Date.now() - r.at > 60_000) recent.delete(k);
    const data = parse(answer.text);
    for (const l of [...listeners]) {
        try {
            l({ key: answer.key, status: answer.status, data, text: answer.text });
        } catch {
            // A page's own trouble.
        }
    }
}

/** The worker told the tabs the outbox as it is now. */
export function fromWorkerMessage(m: Extract<ToTabs, { t: 'writes' }>) {
    if (m.answer) hear(m.answer);
    fromWorker = entriesOf(m.writes, m.waiting, queueable);
    setWaiting(m.waiting);
    note(unsent(fromWorker).length > 0);
    show();
}

/** The tab's link to the worker (realtime.ts), or none: what it held is read again from the worker when it comes. */
export function setLink(shared: Shared | null) {
    link = shared;
    if (!shared) {
        fromWorker = [];
        setWaiting(null);
        show();
        return;
    }
    void shared.read('outbox').then((text) => {
        if (link !== shared || !text) return;
        const kept = parse(text) as { writes?: OutWrite[]; waiting?: Waiting } | null;
        if (!kept?.writes) return;
        fromWorker = entriesOf(kept.writes, kept.waiting ?? null, queueable);
        setWaiting(kept.waiting ?? null);
        show();
    });
}

/** The worker's outbox, where this tab streams through one (joined, or about to: a write waits for the join). */
export const worker = (): Shared | null => (link?.alive() ? link : null);

// ---------- Writes this tab sends itself (no worker) ----------

export function addLocal(entry: Entry) {
    local = [...local.filter((e) => e.key !== entry.key), entry];
    show();
}
export function updateLocal(key: string, patch: Partial<Entry>) {
    local = local.map((e) => (e.key === key ? { ...e, ...patch } : e));
    show();
}
export function removeLocal(key: string) {
    local = local.filter((e) => e.key !== key);
    show();
}

/** How this tab sends one of its own again (app/send.ts sets it). */
let resendLocal: ((entry: Entry) => void) | null = null;
export function onResendLocal(run: (entry: Entry) => void) {
    resendLocal = run;
}

// ---------- What the person asks of a write ----------

/** The entries as they are now, read outside Solid (a signal written is read back as it was until the change settles). */
export const current = (): Entry[] => [...fromWorker, ...local];
const byKey = (key: string) => current().find((e) => e.key === key);

/** Takes a write out: a refused one out of view, or a waiting one the person no longer wants sent. */
export function dismiss(key: string) {
    const e = byKey(key);
    if (!e) return;
    if (e.seq === null) removeLocal(key);
    else {
        // Drawn gone at once; the worker's next word says what it did (the one being sent stays: it may land).
        fromWorker = fromWorker.filter((x) => x.key !== key || x.state === 'sending');
        show();
        link?.act(e.seq, 'dismiss');
    }
}

/** Try now: a write waiting for the network or its next try; or send an unsure or expired one again, as asked. */
export function retry(key: string) {
    const e = byKey(key);
    if (!e) return;
    if (e.seq === null) {
        if (e.state === 'waiting') resendLocal?.(e);
        return;
    }
    link?.act(e.seq, e.state === 'unsure' || e.state === 'expired' ? 'resend' : 'now');
}

/** Of a kind, about one target (a conversation, an item): what to draw there. */
export const about = (kind: WriteKind, target: string | null): Entry[] => entries().filter((e) => e.kind === kind && e.target === target);

// ---------- Writes a page shows itself while it waits for their first try ----------

/**
 * Keys whose first try the page that made them is waiting on (the composer, busy until it is answered): no list
 * draws them as pending meanwhile, and their answer is the page's to put in place (with its view transition), so
 * an online write looks as it did before there was an outbox.
 */
const own = new Set<string>();
const [ownTick, setOwnTick] = createSignal(0);
export function holdOwn(key: string, on: boolean) {
    if (on) own.add(key);
    else own.delete(key);
    setOwnTick(ownTick() + 1);
}
/** Whether a page is waiting on this write's first try; reactive. */
export const isOwn = (key: string): boolean => (ownTick(), own.has(key));
/** The same, read outside Solid. */
export const ownNow = (key: string): boolean => own.has(key);
