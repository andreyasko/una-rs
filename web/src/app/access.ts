/**
 * Accessibility choices kept per browser, as UNA's and NEO's: Increase contrast and Reduce motion. Each is a switch
 * that shows what applies now, the viewer's choice (`una.contrast`, `una.motion`) or the device's setting until they
 * make one, and turning it keeps the opposite, so Off wins over the device's On. A switch nobody has turned follows
 * the device as it changes, and a choice made in another tab applies here at once.
 *
 * On <html>: `data-contrast="more|less"` once chosen (tokens.css reads the device's `prefers-contrast` until then),
 * and `data-motion="reduce|full"` always, the choice or the device's, so scripts read that and never ask
 * `prefers-reduced-motion`. index.html's inline script sets both before the first paint and keeps them up to date; the
 * signals here are for what draws the switches.
 */
import { createSignal } from 'solid-js';
import { recall, remember } from './storage';

function setting(key: string, on: string, off: string, query: string) {
    /** On, off, or null while the viewer has chosen neither. */
    const read = (): boolean | null => {
        const kept = recall(key);
        return kept === on ? true : kept === off ? false : null;
    };
    const device = window.matchMedia(query);
    const [choice, choose] = createSignal<boolean | null>(read());
    const [asked, setAsked] = createSignal(device.matches);
    device.addEventListener('change', () => setAsked(device.matches));
    window.addEventListener('storage', (e) => {
        if (e.key === null || e.key === key) choose(read());
    });
    return {
        isOn: () => choice() ?? asked(),
        /** Keeps the choice; answers the attribute's value for it. */
        turn: (next: boolean) => {
            const value = next ? on : off;
            choose(next);
            remember(key, value);
            return value;
        },
    };
}

const contrast = setting('una.contrast', 'more', 'less', '(prefers-contrast: more)');
const motion = setting('una.motion', 'reduce', 'full', '(prefers-reduced-motion: reduce)');

export const moreContrast = contrast.isOn;
export const lessMotion = motion.isOn;

export function setMoreContrast(on: boolean) {
    document.documentElement.dataset.contrast = contrast.turn(on);
}

export function setLessMotion(on: boolean) {
    document.documentElement.dataset.motion = motion.turn(on);
}
