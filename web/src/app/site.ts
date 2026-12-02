/** The site's branding (`GET /branding`): its name and logo in the top bar, its accent, its bars' colour. */
import { createSignal } from 'solid-js';
import { get, type Branding } from './api';
import { patiently } from './boot';

const [branding, setBranding] = createSignal<Branding | null>(null);
export { branding };

/**
 * Asks until it answers (boot.ts); meanwhile the bar shows no name, and nothing else depends on it.
 * `carried`: the branding a page una-rs rendered came with, which saves the request.
 */
export async function loadBranding(carried?: Branding): Promise<void> {
    const b = carried ?? (await patiently((signal) => get<Branding>('/branding', signal)));
    setBranding(b);
    document.title = b.name;
    // A site's own accent, bars' colour, mark or logo (brand.ts): after the first paint, outside the first load.
    void import('./brand').then((m) => m.applyBrand(b));
}
