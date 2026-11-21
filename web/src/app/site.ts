/** The site's branding (`GET /branding`): its name in the top bar and on the guest home. */
import { createSignal } from 'solid-js';
import { get, type Branding } from './api';
import { patiently } from './boot';

const [branding, setBranding] = createSignal<Branding | null>(null);
export { branding };

/** Asks until it answers (boot.ts); meanwhile the bar shows no name, and nothing else depends on it. */
export async function loadBranding(): Promise<void> {
    const b = await patiently((signal) => get<Branding>('/branding', signal));
    setBranding(b);
    document.title = b.name;
}
