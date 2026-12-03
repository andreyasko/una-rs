/**
 * Toasts: short notes about what just happened ("Saved"), announced to
 * screen readers (errors at once, the rest at a pause), dismissed by time
 * (an error stays until it is closed, so what failed isn't missed),
 * Escape on a focused one, a swipe or the close button. F6 moves focus into
 * the region and back. The only file that imports UI SDK's toast.
 *
 * The app doesn't import this file to show one: `app/notify.ts` queues the
 * note and loads this, so the first toast pays for the code and the first
 * load doesn't. `data-ui="toast"` marks each for tests.
 */
import { onCleanup, onSettled } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { createToaster, Toast, ToastClose, ToastDescription, ToastRegion, ToastTitle } from '@ui-sdk/solid/toast';
import './ui.css';

export type Note = { title: string; description?: string; kind?: 'success' | 'error' | 'info' };

export function Toasts(props: {
    /** Hands over what is queued, then each new note, and returns how to stop. */
    listen: (show: (note: Note) => void) => () => void;
    closeLabel: string;
}): JSX.Element {
    const toaster = createToaster();
    onSettled(() => {
        const stop = props.listen((note) => {
            const options = { description: note.description, duration: note.kind === 'error' ? Infinity : 4000 };
            if (note.kind === 'error') toaster.error(note.title, options);
            else if (note.kind === 'success') toaster.success(note.title, options);
            else toaster(note.title, options);
        });
        onCleanup(stop);
    });
    onCleanup(() => toaster.dismiss());
    return (
        <ToastRegion class="ui-toasts" toaster={toaster} side="bottom" align="end">
            {() => (
                <Toast class="ui-toast" data-ui="toast">
                    <span class="ui-toast-icon" aria-hidden="true" />
                    <div class="ui-toast-text">
                        <ToastTitle class="ui-toast-title" />
                        <ToastDescription class="ui-toast-description" />
                    </div>
                    <ToastClose class="button ghost icon small" aria-label={props.closeLabel}>
                        <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                            <path d="M18 6 6 18M6 6l12 12" />
                        </svg>
                    </ToastClose>
                </Toast>
            )}
        </ToastRegion>
    );
}
