/**
 * Which screen size the window is now, by the frame's breakpoints (and UNA's "Hidden on"): desktops
 * from 1024 px, tablets from 641 px, phones below. The navigation's
 * arrangement is chosen per screen size (app/navigation.ts); CSS lays out
 * the first frame by the same widths (app.css), and the frame draws each
 * part where it belongs with this.
 */
import { createSignal } from 'solid-js';

export type Screen = 'desktop' | 'tablet' | 'phone';

const desktop = matchMedia('(min-width: 1024px)');
const tablet = matchMedia('(min-width: 641px)');
const now = (): Screen => (desktop.matches ? 'desktop' : tablet.matches ? 'tablet' : 'phone');
const [screen, setScreen] = createSignal<Screen>(now());
for (const q of [desktop, tablet]) q.addEventListener('change', () => setScreen(now()));

export { screen };
