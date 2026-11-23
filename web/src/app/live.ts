/** What the realtime socket (realtime.ts, loaded later) has learned: its state and the badges' counts. */
import { createSignal } from 'solid-js';

export type Status = 'off' | 'connecting' | 'live' | 'waiting';

const [status, setStatus] = createSignal<Status>('off');
const [badges, setBadges] = createSignal<Record<string, number>>({});
export { status, setStatus, badges, setBadges };

/** What one round of the change stream answered (`POST /sync`'s shape, docs/sync-design.md, section 2). */
export type SyncData = {
    cursor?: string;
    badges?: Record<string, number>;
    more?: boolean;
    reset?: boolean;
    changes?: { type: string; id: string; version?: string | null; data?: unknown; gone?: boolean }[];
    lists?: Record<string, { entries: { type: string; id: string; version?: string | null; data?: unknown }[]; gap: boolean }>;
};
export type Held = { type: string; id: string; version: string };

/**
 * The seam between the socket and whoever keeps entities: one keeper (the member app's store, member/store.ts)
 * says what it holds when the socket says hello, hears every `sync` frame, and is handed `send` while the socket
 * is open, to hold more and to let go (`hold`, `release`).
 */
export const stream: {
    holding?: () => { holds: Held[]; heads: Record<string, string> };
    frame?: (data: SyncData) => void;
    send?: (message: { type: 'hold'; holds: Held[]; heads?: Record<string, string> } | { type: 'release'; holds: Held[] }) => void;
} = {};
