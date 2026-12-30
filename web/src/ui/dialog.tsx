/**
 * Modal dialogs. The only file that imports UI SDK's dialog: it traps focus,
 * makes the page behind inert, closes on Escape, and gives focus back to
 * what opened it.
 *
 * - `Prompt`: opened by the app (`open`), for what the app has to ask, such
 *   as the /me/confirm dialog. It can't be dismissed by accident: a press
 *   outside does nothing, and Escape asks `onDismiss`, which decides.
 *
 * - `Sheet`: a dismissible dialog slid up from the bottom of the screen, for
 *   choices the page offers (the phone bar's More). Escape, a press outside,
 *   the close icon or a swipe down close it; focus goes back to
 *   `finalFocus`.
 *
 * - `Drawer`: a dismissible dialog slid in from the inline-start edge, for
 *   the navigation on phones whose site lays it out vertically. Escape, a
 *   press outside or the close icon close it; focus goes back to
 *   `finalFocus`.
 *
 * Reasons are the wrapper's words, never UI SDK's. `data-ui` marks the parts
 * for tests (scripts/e2e.mjs); they stay the same whatever is underneath.
 */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import {
    Dialog as Root,
    DialogBackdrop,
    DialogClose,
    DialogContent,
    DialogDescription,
    DialogTitle,
} from '@ui-sdk/solid/dialog';
import { ScrollBar } from './scrollbar';
import './ui.css';

/** Why a dialog opened or closed. */
export type DialogReason = 'trigger' | 'escape' | 'outside' | 'close' | 'other';

const REASONS: Record<string, DialogReason> = {
    'trigger-press': 'trigger',
    'escape-key': 'escape',
    'outside-press': 'outside',
    'close-press': 'close',
};

const X = () => (
    <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
        <path d="M18 6 6 18M6 6l12 12" />
    </svg>
);

/** A dialog the app opens: `open` is the app's, and so is closing it. */
export function Prompt(props: {
    open: boolean;
    title: string;
    description?: string;
    closeLabel: string;
    children: JSX.Element;
    /** The close icon or Escape: the app decides whether that closes it. */
    onDismiss: (reason: DialogReason) => void;
    /** Where focus goes when it opens: a CSS selector inside it; the first field when left out. */
    initialFocus?: string;
    /** Where focus goes when it closes; the element that had it before it opened when left out. */
    finalFocus?: HTMLElement | null;
    onSettled?: (open: boolean) => void;
    /** A class of the caller's beside `ui-dialog`, for one that needs more room. */
    class?: string;
}): JSX.Element {
    return (
        <Root
            open={props.open}
            dismissible={false}
            closeOnOutsidePress={false}
            onDismissAttempt={(d) => {
                if (d.reason === 'escape-key') props.onDismiss('escape');
            }}
            onOpenChange={(open, d) => {
                // Only the close icon gets here: Escape and outside presses are refused above.
                if (!open) {
                    d.cancel();
                    props.onDismiss(REASONS[d.reason] ?? 'other');
                }
            }}
            onOpenChangeComplete={(open) => props.onSettled?.(open)}
        >
            <DialogBackdrop class="ui-backdrop" />
            <DialogContent
                class={props.class ? `ui-dialog ${props.class}` : 'ui-dialog'}
                data-ui="prompt"
                initialFocus={props.initialFocus}
                finalFocus={props.finalFocus && props.finalFocus.isConnected ? props.finalFocus : undefined}
            >
                <DialogTitle class="ui-dialog-title">{props.title}</DialogTitle>
                <Show when={props.description}>{(d) => <DialogDescription class="ui-dialog-description">{d()}</DialogDescription>}</Show>
                {props.children}
                <DialogClose class="button ghost icon small ui-dialog-x" data-ui="prompt-close" aria-label={props.closeLabel}>
                    <X />
                </DialogClose>
                <ScrollBar />
            </DialogContent>
        </Root>
    );
}

/** A sheet the app opens and the person closes as they like. */
export function Sheet(props: {
    open: boolean;
    title: string;
    closeLabel: string;
    children: JSX.Element;
    onOpenChange: (open: boolean) => void;
    finalFocus?: HTMLElement | null;
    /** A class of the caller's beside `ui-sheet`, for a sheet that is laid out otherwise on wide screens. */
    class?: string;
    /** Once it has finished opening or closing. */
    onSettled?: (open: boolean) => void;
    /** Where focus goes when it opens: a CSS selector inside it; the first control when left out. */
    initialFocus?: string;
}): JSX.Element {
    return (
        <Root open={props.open} presentation="sheet" onOpenChange={(open) => props.onOpenChange(open)} onOpenChangeComplete={(open) => props.onSettled?.(open)}>
            <DialogBackdrop class="ui-backdrop" />
            <DialogContent class={props.class ? `ui-sheet ${props.class}` : 'ui-sheet'} data-ui="sheet" initialFocus={props.initialFocus} finalFocus={props.finalFocus && props.finalFocus.isConnected ? props.finalFocus : undefined}>
                <DialogTitle class="ui-dialog-title">{props.title}</DialogTitle>
                {props.children}
                <DialogClose class="button ghost icon small ui-dialog-x" data-ui="sheet-close" aria-label={props.closeLabel}>
                    <X />
                </DialogClose>
                <ScrollBar />
            </DialogContent>
        </Root>
    );
}

/** A drawer the app opens from the start edge and the person closes as they like. */
export function Drawer(props: {
    open: boolean;
    title: string;
    closeLabel: string;
    children: JSX.Element;
    onOpenChange: (open: boolean) => void;
    finalFocus?: HTMLElement | null;
    /** The title is for screen readers only: the drawer's own head says what it is. */
    hiddenTitle?: boolean;
}): JSX.Element {
    return (
        <Root open={props.open} onOpenChange={(open) => props.onOpenChange(open)}>
            <DialogBackdrop class="ui-backdrop" />
            <DialogContent class="ui-drawer" data-ui="drawer" finalFocus={props.finalFocus && props.finalFocus.isConnected ? props.finalFocus : undefined}>
                <DialogTitle class={props.hiddenTitle ? 'ui-dialog-title visually-hidden' : 'ui-dialog-title'}>{props.title}</DialogTitle>
                {props.children}
                <DialogClose class="button ghost icon small ui-dialog-x" data-ui="drawer-close" aria-label={props.closeLabel}>
                    <X />
                </DialogClose>
                <ScrollBar />
            </DialogContent>
        </Root>
    );
}
