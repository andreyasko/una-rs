/** What the realtime socket (realtime.ts, loaded later) has learned: its state and the badges' counts. */
import { createSignal } from 'solid-js';

export type Status = 'off' | 'connecting' | 'live' | 'waiting';

const [status, setStatus] = createSignal<Status>('off');
const [badges, setBadges] = createSignal<Record<string, number>>({});
export { status, setStatus, badges, setBadges };
