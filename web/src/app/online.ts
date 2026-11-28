/**
 * Whether the browser says it is online, as a signal, and the words an online-only control says while it isn't
 * (docs/web-offline.md, "What waits and what doesn't"): the writes the outbox keeps (sync/writes.ts) can be made
 * offline; everything else is disabled with this reason, and `send` refuses it at once with `offline`.
 */
import { createSignal } from 'solid-js';
import { t } from './i18n';

const [online, setOnline] = createSignal(typeof navigator === 'undefined' || navigator.onLine !== false);
addEventListener('online', () => setOnline(true));
addEventListener('offline', () => setOnline(false));
export { online };

/** Why an online-only control is disabled now: the reason's words, or undefined while online. */
export const needsNetwork = (): string | undefined => (online() ? undefined : t('web.offline.needs_network'));
