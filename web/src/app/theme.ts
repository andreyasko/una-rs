/**
 * Light, dark or the system's. The choice is per browser (`una.theme`) and
 * is set as `data-theme` on `<html>`, which the tokens in `tokens.css` read;
 * without one the system's `prefers-color-scheme` decides. index.html's
 * inline script sets it before the first paint, so a dark page never
 * flashes light; una-rs allows that script by its hash (una-web.json).
 */
import { createSignal } from 'solid-js';
import { recall, remember } from './storage';

export type Theme = 'system' | 'light' | 'dark';

const stored = recall('una.theme');
const [theme, setThemeSignal] = createSignal<Theme>(stored === 'light' || stored === 'dark' ? stored : 'system');
export { theme };

export function setTheme(next: Theme) {
    setThemeSignal(next);
    remember('una.theme', next === 'system' ? null : next);
    if (next === 'system') delete document.documentElement.dataset.theme;
    else document.documentElement.dataset.theme = next;
}
