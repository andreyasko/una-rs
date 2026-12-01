/**
 * Accessibility choices kept per browser, as UNA's and NEO's: Increase contrast (the device's, on or
 * off) and Reduce motion (the device's, or on). Set as `data-contrast="more|less"` and
 * `data-motion="reduce"` on <html>, which tokens.css reads; index.html's inline script sets them
 * before the first paint. Off wins over the device's `prefers-contrast: more`.
 */
import { createSignal } from 'solid-js';
import { recall, remember } from './storage';

export type Contrast = 'system' | 'more' | 'less';
export type Motion = 'system' | 'reduce';

const storedContrast = recall('una.contrast');
const [contrast, setContrastSignal] = createSignal<Contrast>(storedContrast === 'more' || storedContrast === 'less' ? storedContrast : 'system');
const [motion, setMotionSignal] = createSignal<Motion>(recall('una.motion') === 'reduce' ? 'reduce' : 'system');
export { contrast, motion };

export function setContrast(next: Contrast) {
    setContrastSignal(next);
    remember('una.contrast', next === 'system' ? null : next);
    if (next === 'system') delete document.documentElement.dataset.contrast;
    else document.documentElement.dataset.contrast = next;
}

export function setMotion(next: Motion) {
    setMotionSignal(next);
    remember('una.motion', next === 'system' ? null : next);
    if (next === 'system') delete document.documentElement.dataset.motion;
    else document.documentElement.dataset.motion = next;
}
