/** The site's branding (`GET /branding`): its name in the top bar and on the guest home. */
import { createSignal } from 'solid-js';
import { get, type Branding } from './api';

const [branding, setBranding] = createSignal<Branding | null>(null);
export { branding };

/** `carried`: the branding a page una-rs rendered came with, which saves the request. */
export async function loadBranding(carried?: Branding): Promise<void> {
    try {
        const b = carried ?? (await get<Branding>('/branding'));
        setBranding(b);
        document.title = b.name;
    } catch {
        // The bar shows no name; nothing else depends on it.
    }
}
