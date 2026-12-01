/** The site's branding (`GET /branding`): its name and logo in the top bar, its accent, its bars' colour. */
import { createSignal } from 'solid-js';
import { get, type Branding } from './api';
import { patiently } from './boot';
import { setSiteBar } from './theme';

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
    applyBrand(b);
}

/** UNA's blue (tokens.css `--accent-600`) and page colour, which a site that hasn't chosen its own keeps. */
const DEFAULT_ACCENT = '#2563eb';
const DEFAULT_BAR = '#f4f4f5';
/**
 * A site's own accent as tokens.css's step scale, as UNA's Designer sends one: the colour is step 600, the
 * fills' hover and pressed are 700 and 800, accent words 700 (300 in dark), each mixed from it.
 */
const STEPS: [number, string][] = [
    [50, 'white 92%'], [100, 'white 84%'], [200, 'white 72%'], [300, 'white 52%'], [400, 'white 30%'], [500, 'white 14%'],
    [700, 'black 18%'], [800, 'black 32%'], [900, 'black 45%'], [950, 'black 65%'],
];

/** What branding sets beyond the words: the accent, the bars' colour and the mark in the bar (tokens.css). */
function applyBrand(b: Branding) {
    const style = document.documentElement.style;
    const accent = /^#[0-9a-f]{6}$/i.test(b.accent_color) && b.accent_color.toLowerCase() !== DEFAULT_ACCENT ? b.accent_color : null;
    style.removeProperty('--accent-600');
    for (const [step] of STEPS) style.removeProperty(`--accent-${step}`);
    if (accent) {
        style.setProperty('--accent-600', accent);
        for (const [step, mix] of STEPS) style.setProperty(`--accent-${step}`, `color-mix(in oklab, ${accent}, ${mix})`);
    }
    setSiteBar(/^#[0-9a-f]{6}$/i.test(b.theme_color) && b.theme_color.toLowerCase() !== DEFAULT_BAR ? b.theme_color : null);
    const mark = b.images.mark;
    const dark = b.images.mark_dark ?? mark;
    for (const [name, src] of [['--brand-mark-light', mark], ['--brand-mark-dark', dark]] as const) {
        if (src) style.setProperty(name, `url(${JSON.stringify(src)})`);
        else style.removeProperty(name);
    }
}
