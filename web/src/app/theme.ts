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

/**
 * Runs `change` with every transition off (`data-switching`, tokens.css), so a
 * theme switch doesn't fade each control's colours at once: they're turned
 * off, the new styles are flushed, and they come back after the next frame.
 * An attribute rather than an injected <style>, which the CSP refuses.
 */
export function withoutTransitions(change: () => void) {
    const root = document.documentElement;
    root.dataset.switching = '';
    change();
    void getComputedStyle(root).color;
    requestAnimationFrame(() => requestAnimationFrame(() => delete root.dataset.switching));
}

export function setTheme(next: Theme) {
    setThemeSignal(next);
    remember('una.theme', next === 'system' ? null : next);
    withoutTransitions(() => {
        if (next === 'system') delete document.documentElement.dataset.theme;
        else document.documentElement.dataset.theme = next;
    });
}

const storedDensity = recall('una.density');
const [density, setDensitySignal] = createSignal<Density>(storedDensity === 'compact' ? 'compact' : 'standard');
export { density };

export function setDensity(next: Density) {
    setDensitySignal(next);
    remember('una.density', next === 'compact' ? 'compact' : null);
    if (next === 'compact') document.documentElement.dataset.density = 'compact';
    else delete document.documentElement.dataset.density;
}
