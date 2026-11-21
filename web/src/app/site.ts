/** The site's branding (`GET /branding`): its name in the top bar and on the guest home. */
import { createSignal } from 'solid-js';
import { get, type Branding } from './api';

const [branding, setBranding] = createSignal<Branding | null>(null);
export { branding };

export async function loadBranding(): Promise<void> {
    try {
        const b = await get<Branding>('/branding');
        setBranding(b);
        document.title = b.name;
    } catch {
        // The bar shows no name; nothing else depends on it.
    }
}
