/**
 * The outbox's sender, in the sync worker (docs/web-offline.md, "The outbox"). Tabs hand it writes with keys they
 * made; the core keeps each in the store (one commit, before the tab hears it is kept) and says which goes next;
 * this sends it with its key and says how it went, and the core takes the next in the same transaction.
 *
 * - **Who it sends as.** Before its first write, and again after any `401` or `403 csrf_failed`, it asks `GET /me`
 *   itself and goes on only when the answer is the account and profile the store is theirs, taking the CSRF token
 *   from that same answer. una-rs binds the token to the session (crates/una-identity), so a write can only run as
 *   the session `/me` answered for: never another account's, whatever the cookie became meanwhile.
 * - **Whose keys it sends with**, as the core names them, are the store's account and profile (`keysOf`): una-rs
 *   keeps a key a week for the account, bound to the profile, so a write that may have run is sent again by itself
 *   after a new sign-in of theirs too, for just under a week from its first try; past that, or when the server says
 *   the key was sent as another profile, it is kept as "May not have been sent".
 * - Nothing is tried while the browser says it is offline, so a write made offline isn't counted as tried.
 * - Every change goes to every tab whole (`writes`), with the server's answer of a write just accepted.
 */
import type { Answer, NewWrite, OutWrite, ToTabs, Waiting, Who } from './protocol';
import { queueable } from './writes';

/** A store's answer: at once from the wasm core, later from the desktop app's native one (sync/worker.ts). */
export type Maybe<T> = T | Promise<T>;

export type OutboxStore = {
    enqueueThenNext(write: string, now: number, session?: string | null): Maybe<string>;
    nextWrite(now: number, session: string): Maybe<string | undefined>;
    settleThenNext(seq: number, outcome: string, now: number, session: string): Maybe<string>;
    nextDue(): Maybe<number | undefined>;
    signedIn(now: number): Maybe<void>;
    online(now: number): Maybe<void>;
    writes(): Maybe<string>;
    dismiss(seq: number): Maybe<boolean>;
    resend(seq: number, now: number): Maybe<boolean>;
};

type Kept = Omit<OutWrite, 'sending'> & { next_at: number; session?: string | null; tried_at?: number | null };
type Gate = 'unknown' | 'checking' | 'ok' | 'sign_in' | 'other' | 'held';

/** How often, at most, writes waiting for sign-in ask `GET /me` whether someone signed in again. */
const SIGN_IN_EVERY_MS = 30_000;
/** A `/me` that didn't answer is asked again after this. */
const GATE_AGAIN_MS = 5_000;
/** How long a hold (a profile switch on its way) lasts at most. */
const HOLD_MS = 15_000;

export class Pump {
    private gate: Gate = 'unknown';
    private token: string | null = null;
    private session: string | null = null;
    private out: number | null = null;
    private timer: ReturnType<typeof setTimeout> | undefined;
    private askedAt = 0;
    private holding: ReturnType<typeof setTimeout> | undefined;
    private stopped = false;
    /** The last request (`/me`, or a write after its tries) got no answer: writes wait as if offline. */
    private unreachable = false;

    constructor(
        private store: OutboxStore,
        private who: Who,
        private base: string,
        private me: string,
        private tell: (message: ToTabs) => void,
        private k: string,
    ) {
        addEventListener('online', this.online);
        addEventListener('offline', this.offline);
    }

    private offline = () => this.publish();

    /**
     * Keeps a tab's write; answers it as kept, and sends it at once when it can. The tabs hear the outbox with it
     * (`writes`) before the tab hears it is kept.
     */
    async enqueue(write: NewWrite): Promise<{ ok: boolean; seq?: number; sending?: boolean; error?: string }> {
        if (this.stopped) return { ok: false, error: 'stopped' };
        const rule = queueable(write.method, write.path, write.body);
        if (!rule) return { ok: false, error: 'not queued' };
        const plain: NewWrite = { method: write.method, path: write.path, body: write.body, key: write.key, meta: write.meta, ...(rule.slot ? { slot: rule.slot } : {}) };
        let kept: { kept: Kept; next: Kept | null };
        try {
            const now = Date.now();
            const ready = this.gate === 'ok' && navigator.onLine && this.out === null && this.session;
            kept = JSON.parse(await this.store.enqueueThenNext(JSON.stringify(plain), now, ready ? this.session : null));
        } catch (e) {
            return { ok: false, error: String((e as Error)?.message ?? e) };
        }
        const sending = kept.next?.seq === kept.kept.seq;
        if (kept.next) await this.transmit(kept.next);
        else {
            await this.publish();
            void this.kick();
        }
        return { ok: true, seq: kept.kept.seq, sending };
    }

    /**
     * Sends nothing until `release`, or for fifteen seconds: the session is about to act as another profile (app/auth.ts),
     * and the token stays the session's, so what goes then would go as them. Resolves once a write out has settled.
     * After it, `/me` is asked again before anything goes, and says whose the session is by then.
     */
    hold(release = false): Promise<boolean> {
        clearTimeout(this.holding);
        if (release) {
            if (this.gate === 'held') this.gate = 'unknown';
            void this.kick();
            return Promise.resolve(true);
        }
        this.gate = 'held';
        clearTimeout(this.timer);
        this.holding = setTimeout(() => this.hold(true), HOLD_MS);
        return this.drain(3000);
    }

    /** What the person asked of a write. */
    async act(seq: number, act: 'dismiss' | 'resend' | 'now') {
        try {
            if (act === 'dismiss') await this.store.dismiss(seq);
            else if (act === 'resend') await this.store.resend(seq, Date.now());
            else {
                await this.store.online(Date.now());
                // Asked to try now: a session that ended is asked about again at once.
                if (this.gate === 'sign_in') this.gate = 'unknown';
            }
        } catch (e) {
            console.warn('sync: the outbox could not do that', e);
        }
        await this.publish();
        await this.kick();
    }

    /** The outbox as it is, as the tabs are told it. */
    async snapshot(): Promise<{ writes: OutWrite[]; waiting: Waiting }> {
        let writes: Kept[] = [];
        try {
            writes = JSON.parse(await this.store.writes());
        } catch {
            // Told as empty; the next change tells it again.
        }
        return {
            writes: writes.map(({ next_at: _n, session: _s, tried_at: _t, ...w }) => ({ ...w, sending: w.seq === this.out })),
            waiting: this.waiting(writes),
        };
    }

    private waiting(writes: Kept[]): Waiting {
        if (!writes.some((w) => w.state === 'pending' || w.state === 'waiting_sign_in' || w.state === 'in_flight')) return null;
        // Another person's session can't send this store's writes either: they wait for its own to sign in.
        if (this.gate === 'sign_in' || this.gate === 'other' || writes.some((w) => w.state === 'waiting_sign_in')) return 'sign_in';
        // The browser says it is online, but nothing answers (the server is down, the network drops what it sends).
        if (!navigator.onLine || this.unreachable) return 'offline';
        return null;
    }

    publish = async (answer?: Answer) => {
        if (this.stopped) return;
        const { writes, waiting } = await this.snapshot();
        if (this.stopped) return;
        this.tell({ t: 'writes', k: this.k, writes, waiting, ...(answer ? { answer } : {}) });
    };

    /** The socket opened, or the browser is online again: what waited for time alone may go now. */
    online = async () => {
        if (this.stopped) return;
        try {
            await this.store.online(Date.now());
        } catch {
            // Its timer sends it.
        }
        if (this.gate === 'sign_in') this.gate = 'unknown';
        await this.publish();
        await this.kick();
    };

    /** Whether nothing stops a write going now: asked again after the store answers, which the native one does later. */
    private idle() {
        return !(this.stopped || this.out !== null || this.gate === 'other' || this.gate === 'checking' || this.gate === 'held');
    }

    /** Sends the next write if one may go now; else waits for its time. */
    kick = async () => {
        if (!this.idle()) return;
        clearTimeout(this.timer);
        if (!navigator.onLine) return;
        let writes: Kept[];
        try {
            writes = JSON.parse(await this.store.writes());
        } catch {
            return;
        }
        if (!this.idle()) return;
        const sendable = writes.some((w) => w.state === 'pending' || w.state === 'waiting_sign_in');
        if (!sendable) return;
        if (this.gate !== 'ok') {
            if (this.gate === 'sign_in' && Date.now() - this.askedAt < SIGN_IN_EVERY_MS) {
                this.timer = setTimeout(this.kick, SIGN_IN_EVERY_MS - (Date.now() - this.askedAt));
                return;
            }
            void this.check();
            return;
        }
        let next: Kept | null = null;
        try {
            const w = await this.store.nextWrite(Date.now(), this.session!);
            next = w ? JSON.parse(w) : null;
        } catch (e) {
            console.warn('sync: the outbox could not be read', e);
        }
        if (next) await this.transmit(next);
        else {
            await this.publish();
            await this.later();
        }
    };

    private async later() {
        clearTimeout(this.timer);
        let due: number | undefined;
        try {
            due = await this.store.nextDue();
        } catch {
            return;
        }
        if (this.stopped) return;
        clearTimeout(this.timer);
        if (due != null) this.timer = setTimeout(this.kick, Math.max(0, due - Date.now()));
    }

    /** Asks `GET /me` who the session is, and takes its CSRF token: writes go only as the store's own profile. */
    private async check() {
        const was = this.gate;
        this.gate = 'checking';
        this.askedAt = Date.now();
        try {
            const answer = await fetch(this.me, { credentials: 'same-origin', headers: { accept: 'application/json' } });
            if (this.stopped) return;
            if (answer.status === 401) {
                this.gate = 'sign_in';
                this.token = this.session = null;
                void this.publish();
                this.timer = setTimeout(this.kick, SIGN_IN_EVERY_MS);
                return;
            }
            if (!answer.ok) throw new Error(`/me: ${answer.status}`);
            const now = (await answer.json()) as { account?: { id?: string }; active_profile_id?: string | null; csrf_token?: string | null };
            if (now.account?.id !== this.who.account || now.active_profile_id !== this.who.profile || !now.csrf_token) {
                // Someone else's session: nothing of this store is sent in it. The socket's own check closes the store.
                this.gate = 'other';
                this.token = this.session = null;
                void this.publish();
                return;
            }
            this.unreachable = false;
            this.token = now.csrf_token;
            this.session = keysOf(this.who);
            // Held meanwhile (a profile switch began): stays held, and asks again after.
            if ((this.gate as Gate) === 'held') return;
            this.gate = 'ok';
            // Signed in as them: what waited for it may go.
            await this.store.signedIn(Date.now());
        } catch {
            if (this.stopped) return;
            this.gate = was === 'sign_in' ? 'sign_in' : 'unknown';
            // Nothing answered: what waits is said to wait, rather than to be on its way.
            this.unreachable = true;
            void this.publish();
            this.timer = setTimeout(this.kick, GATE_AGAIN_MS);
            return;
        }
        await this.kick();
    }

    /** Sends a write the core took; the tabs hear it is on its way first. */
    private async transmit(w: Kept) {
        this.out = w.seq;
        await this.publish();
        void this.post(w);
    }

    private async post(w: Kept) {
        const headers: Record<string, string> = { accept: 'application/json', 'idempotency-key': w.key };
        if (this.token) headers['x-csrf-token'] = this.token;
        if (w.body != null) headers['content-type'] = 'application/json';
        let status = 0;
        let retryAfter: number | undefined;
        let code: string | undefined;
        let text = '';
        // Online, a try that got no answer, or one the server said to come back to in a moment, goes again at once
        // with the same key, twice at most, as app/send.ts does for a write it sends itself: a write made online
        // looks as it did before there was an outbox. Only then does the core say when it goes next.
        for (let tries = 0; ; tries++) {
            status = 0;
            retryAfter = code = undefined;
            text = '';
            try {
                const res = await fetch(this.base + w.path, { method: w.method, credentials: 'same-origin', headers, body: w.body ?? undefined });
                status = res.status;
                text = await res.text();
                const wait = Number(res.headers.get('retry-after'));
                if (Number.isFinite(wait) && wait > 0) retryAfter = Math.min(wait, 3600);
                if (!res.ok) {
                    try {
                        // A field's own refusal says more than `invalid_input` (a text too long, an upload gone), and
                        // is what the page shows; the codes the core reads (`idempotency_in_progress`, `csrf_failed`)
                        // have none.
                        const problem = JSON.parse(text) as { code?: string; errors?: { code?: string }[] };
                        code = problem.errors?.[0]?.code ?? problem.code;
                    } catch {
                        // A problem with no document: its status says it.
                    }
                }
            } catch {
                status = 0;
            }
            if (this.stopped || tries >= 2 || !navigator.onLine) break;
            const soon = code === 'idempotency_in_progress' || (status === 503 && code !== 'provider_unavailable');
            if (status === 0) await pause(500 * 2 ** tries);
            else if (soon && retryAfter !== undefined && retryAfter <= 10) await pause(retryAfter * 1000);
            else break;
        }
        if (this.stopped) return;
        this.unreachable = status === 0;
        let settled: { settled: { state: string }; next: Kept | null };
        try {
            settled = JSON.parse(await this.store.settleThenNext(w.seq, JSON.stringify({ status, retry_after: retryAfter, code }), Date.now(), this.session ?? ''));
        } catch (e) {
            console.warn('sync: a write was not settled', e);
            this.out = null;
            await this.later();
            return;
        }
        this.out = null;
        if (settled.settled.state === 'waiting_sign_in') {
            this.gate = 'sign_in';
            this.token = this.session = null;
            this.askedAt = 0;
        }
        // Accepted or refused: the tabs read the answer (the server's version, or the refusal's fields).
        const sent = settled.settled.state === 'sent' || settled.settled.state === 'refused' ? { key: w.key, status, text } : undefined;
        if (settled.next) {
            this.out = settled.next.seq;
            await this.publish(sent);
            void this.post(settled.next);
        } else {
            await this.publish(sent);
            if (this.gate === 'sign_in') await this.kick();
            else await this.later();
        }
    }

    /** Resolves once no write is out (its answer settled: true), or after `ms` (false): what a closing store waits for. */
    drain(ms: number): Promise<boolean> {
        return new Promise((resolve) => {
            const t0 = Date.now();
            const look = () => (this.out === null ? resolve(true) : Date.now() - t0 > ms ? resolve(false) : setTimeout(look, 25));
            look();
        });
    }

    stop() {
        this.stopped = true;
        clearTimeout(this.timer);
        clearTimeout(this.holding);
        removeEventListener('online', this.online);
        removeEventListener('offline', this.offline);
    }
}

const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));

/**
 * Whose keys the core is told writes go with: the account and the profile, as una-rs keeps them, the same in every
 * session of theirs. It never equals what stores before it kept (a hex digest of a session's CSRF token), so a write
 * that may have run under one of those is "May not have been sent" rather than sent again unseen.
 */
export const keysOf = (who: Who) => `keys:${who.account}/${who.profile}`;
