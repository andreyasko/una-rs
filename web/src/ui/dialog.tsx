/**
 * Modal dialogs. The only file that imports UI SDK's dialog: it traps focus,
 * makes the page behind inert, closes on Escape and an outside press, and
 * gives focus back to what opened it.
 *
 * - `Dialog`: opened by its own button (the spike's, docs/web-ui-sdk.md).
 * - `Prompt`: opened by the app (`open`), for what the app has to ask, such
 *   as the /me/confirm dialog. It can't be dismissed by accident: a press
 *   outside does nothing, and Escape asks `onDismiss`, which decides.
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
    DialogTrigger,
} from '@ui-sdk/solid/dialog';
import './ui.css';

/** Why a dialog opened or closed. */
export type DialogReason = 'trigger' | 'escape' | 'outside' | 'close' | 'other';
export type DialogChange = { reason: DialogReason; value?: string };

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

export function Dialog(props: {
    trigger: JSX.Element;
    title: string;
    description?: string;
    closeLabel: string;
    children: JSX.Element;
    onOpenChange?: (open: boolean, change: DialogChange) => void;
}): JSX.Element {
    return (
        <Root onOpenChange={(open, d) => props.onOpenChange?.(open, { reason: REASONS[d.reason] ?? 'other', value: d.returnValue })}>
            <DialogTrigger class="ui-button" data-ui="dialog-opener">
                {props.trigger}
            </DialogTrigger>
            <DialogBackdrop class="ui-backdrop" />
            <DialogContent class="ui-dialog" data-ui="dialog">
                <DialogTitle class="ui-dialog-title">{props.title}</DialogTitle>
                <Show when={props.description}>{(d) => <DialogDescription class="ui-dialog-description">{d()}</DialogDescription>}</Show>
                {props.children}
                <DialogClose class="ui-icon-button ui-dialog-x" data-ui="dialog-close" aria-label={props.closeLabel}>
                    <X />
                </DialogClose>
            </DialogContent>
        </Root>
    );
}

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
                class="ui-dialog"
                data-ui="prompt"
                initialFocus={props.initialFocus}
                finalFocus={props.finalFocus && props.finalFocus.isConnected ? props.finalFocus : undefined}
            >
                <DialogTitle class="ui-dialog-title">{props.title}</DialogTitle>
                <Show when={props.description}>{(d) => <DialogDescription class="ui-dialog-description">{d()}</DialogDescription>}</Show>
                {props.children}
                <DialogClose class="ui-icon-button ui-dialog-x" data-ui="prompt-close" aria-label={props.closeLabel}>
                    <X />
                </DialogClose>
            </DialogContent>
        </Root>
    );
}
