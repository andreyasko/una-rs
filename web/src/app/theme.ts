/**
 * Light, dark or the system's, plus display density (standard or compact for
 * fine pointers). Choices are per browser (`una.theme`, `una.density`) and
 * set as `data-theme` and `data-density` on `<html>`, which `tokens.css`
 * reads. index.html's inline script sets both before first paint so a page
 * never flashes; una-rs allows that script by its hash (una-web.json).
 */
import { createSignal } from 'solid-js';
import { recall, remember } from './storage';

export type Theme = 'system' | 'light' | 'dark';
export type Density = 'standard' | 'compact';

const stored = recall('una.theme');
const [theme, setThemeSignal] = createSignal<Theme>(stored === 'light' || stored === 'dark' ? stored : 'system');
export { theme };

export function setTheme(next: Theme) {
    setThemeSignal(next);
    remember('una.theme', next === 'system' ? null : next);
    if (next === 'system') delete document.documentElement.dataset.theme;
    else document.documentElement.dataset.theme = next;
    syncBars();
}

/** The site's own colour for the bars in light schemes (branding's theme_color, app/site.ts), when it has one. */
let siteBar: string | null = null;

export function setSiteBar(color: string | null) {
    siteBar = color;
    syncBars();
}

/**
 * The browser's bars (index.html's theme-color, one per scheme) as the page's background, as UNA's:
 * by the system's scheme, or both the chosen theme's when the person chose one, which media
 * queries can't know of. A site's own colour stands for its light background.
 */
function syncBars() {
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
if (document.documentElement.dataset.theme) syncBars();

const storedDensity = recall('una.density');
const [density, setDensitySignal] = createSignal<Density>(storedDensity === 'compact' ? 'compact' : 'standard');
export { density };

export function setDensity(next: Density) {
    setDensitySignal(next);
    remember('una.density', next === 'compact' ? 'compact' : null);
    if (next === 'compact') document.documentElement.dataset.density = 'compact';
    else delete document.documentElement.dataset.density;
}
