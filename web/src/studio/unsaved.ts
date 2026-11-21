/**
 * Unsaved changes, guarded when leaving: an editor says it has some with
 * `useUnsaved(() => changed())` while it is on the page, and Studio's
 * frame (studio.tsx) asks before a navigation in the app takes the viewer
 * away (a link, a group in Configuration, Back), and the browser asks
 * before the tab closes or reloads (`beforeunload`, in the browser's own
 * words, as browsers allow nothing else).
 *
 * In the app the guard is the router's slot for one (`leave.guard`,
 * app/router.tsx), which it asks before a link, `navigate`, Back or
 * Forward moves the page; what asks the viewer is Studio's chunk's.
 */
import { createEffect, createSignal, onCleanup } from 'solid-js';
import { leave } from '../app/router';

const sources = new Set<() => boolean>();

/** Whether any editor on the page has changes it hasn't saved. */
export const dirty = () => [...sources].some((changed) => changed());

/** Says, while the calling component is on the page, whether it has unsaved changes. */
export function useUnsaved(changed: () => boolean) {
    sources.add(changed);
    onCleanup(() => sources.delete(changed));
}

// Counts the times the viewer chose to stay, so a control that started the held navigation can show where they are.
const [stays, setStays] = createSignal(0);

/**
 * Keeps a select that navigates (a language, a settings group) showing
 * `value`, the page's: after Stay, it would otherwise go on showing the
 * choice that was held, and picking that choice again would change nothing.
 */
export function keepOnStay(el: () => HTMLSelectElement | undefined, value: () => string) {
    createEffect(
        () => [stays(), value()] as const,
        ([, v]) => {
            const select = el();
            if (select && select.value !== v) select.value = v;
        },
    );
}

/** A navigation held until the viewer answers: where it was going. */
export type Held = { go: () => void };

/**
 * Installs the guard for the router's navigations and the tab's unloading.
 * `held` is the navigation waiting for an answer, for the frame to ask
 * about; `leave` lets it go, `stay` drops it.
 */
export function useLeaveGuard() {
    const [held, setHeld] = createSignal<Held | null>(null);
    let letThrough = false;
    const guard = (go: () => void) => {
        if (letThrough) {
            letThrough = false;
            return true;
        }
        if (!dirty()) return true;
        setHeld({
            go: () => {
                letThrough = true;
                go();
            },
        });
        return false;
    };
    leave.guard = guard;
    const unload = (e: BeforeUnloadEvent) => {
        if (!dirty()) return;
        e.preventDefault();
        // Older browsers ask only when this is set.
        e.returnValue = '';
    };
    window.addEventListener('beforeunload', unload);
    onCleanup(() => {
        if (leave.guard === guard) leave.guard = undefined;
        window.removeEventListener('beforeunload', unload);
    });
    return {
        held,
        leave: () => {
            const h = held();
            setHeld(null);
            h?.go();
        },
        stay: () => {
            setHeld(null);
            setStays(stays() + 1);
        },
    };
}
