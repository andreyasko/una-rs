/**
 * What branding sets beyond the words, and the browser's bars: loaded once branding has answered
 * (app/site.ts), so the first load carries none of it; from then on it follows the theme a person chooses.
 */
import type { Branding } from './api';

/** UNA's blue (tokens.css `--accent-600`) and page colour, which a site that hasn't chosen its own keeps. */
const DEFAULT_ACCENT = '#2563eb';
const DEFAULT_BAR = '#f4f4f5';

/** The site's own colour for the bars in light schemes (branding's theme_color), when it has one. */
let siteBar: string | null = null;

/**
 * The browser's bars (index.html's theme-color, one per scheme) as the page's background, as UNA's:
 * by the system's scheme, or both the chosen theme's when the person chose one, which media
 * queries can't know of. A site's own colour stands for its light background.
 */
export function syncBars() {
    const root = document.documentElement;
    const forced = root.dataset.theme === 'light' || root.dataset.theme === 'dark' ? root.dataset.theme : undefined;
    const bg = getComputedStyle(root).getPropertyValue('--bg').trim();
    for (const meta of document.querySelectorAll<HTMLMetaElement>('meta[name="theme-color"][media]')) {
        const own = (meta.dataset.scheme ??= meta.media.includes('dark') ? 'dark' : 'light');
        const base = (meta.dataset.base ??= meta.content);
        const scheme = forced ?? own;
        meta.content = scheme === 'light' && siteBar ? siteBar : forced ? bg || base : base;
    }
}

// A theme the person chooses (app/theme.ts sets data-theme on <html>) moves the bars with it.
new MutationObserver(syncBars).observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });

/**
 * A site's own accent as tokens.css's step scale, as UNA's Designer sends one: the colour is step 600, the
 * fills' hover and pressed are 700 and 800, accent words 700 (300 in dark), each mixed from it.
 */
const STEPS: [number, string][] = [
    [50, 'white 92%'], [100, 'white 84%'], [200, 'white 72%'], [300, 'white 52%'], [400, 'white 30%'], [500, 'white 14%'],
    [700, 'black 18%'], [800, 'black 32%'], [900, 'black 45%'], [950, 'black 65%'],
];
const HEX = /^#[0-9a-f]{6}$/i;

/** The accent, the bars' colour, and the mark or logo in the bar (tokens.css), from branding; a default puts tokens.css's back. */
export function applyBrand(b: Branding) {
    const style = document.documentElement.style;
    const accent = HEX.test(b.accent_color) && b.accent_color.toLowerCase() !== DEFAULT_ACCENT ? b.accent_color : null;
    style.removeProperty('--accent-600');
    for (const [step] of STEPS) style.removeProperty(`--accent-${step}`);
    if (accent) {
        style.setProperty('--accent-600', accent);
        for (const [step, mix] of STEPS) style.setProperty(`--accent-${step}`, `color-mix(in oklab, ${accent}, ${mix})`);
    }
    siteBar = HEX.test(b.theme_color) && b.theme_color.toLowerCase() !== DEFAULT_BAR ? b.theme_color : null;
    syncBars();
    // The mark, and a full logo, which takes the mark's place and hides the name but for screen readers (app.css).
    // A branding kept from before (the offline kit) may lack the images: then there are none.
    const { mark, mark_dark, logo, logo_dark } = b.images ?? {};
    const urls: [string, string | undefined][] = [
        ['--brand-mark-light', mark], ['--brand-mark-dark', mark_dark ?? mark],
        ['--brand-logo-light', logo], ['--brand-logo-dark', logo_dark ?? logo],
    ];
    for (const [name, src] of urls) {
        if (src) style.setProperty(name, `url(${JSON.stringify(src)})`);
        else style.removeProperty(name);
    }
    if (logo) document.documentElement.dataset.brandLogo = '';
    else delete document.documentElement.dataset.brandLogo;
}
