/**
 * A modal dialog opened by a button. The only file that imports UI SDK's
 * dialog: it traps focus, closes on Escape and an outside press, and gives
 * focus back to the button that opened it.
 *
 * `data-ui` marks the parts for tests (spike/solid/a11y.mjs); they are the
 * wrapper's, and stay the same whatever library is underneath.
 */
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

/** Why a dialog opened or closed, in the wrapper's words (UI SDK's reasons are mapped, never passed on). */
export type DialogReason = 'trigger' | 'escape' | 'outside' | 'close' | 'other';
/** What `onOpenChange` hears: why, and on a close by a `DialogButton`, its `value`. */
export type DialogChange = { reason: DialogReason; value?: string };

const REASONS: Record<string, DialogReason> = {
    'trigger-press': 'trigger',
    'escape-key': 'escape',
    'outside-press': 'outside',
    'close-press': 'close',
};

export function Dialog(props: {
    /** The opener's text. */
    trigger: JSX.Element;
    title: string;
    description?: string;
    /** The close icon's accessible name, from the catalog. */
    closeLabel: string;
    children: JSX.Element;
    onOpenChange?: (open: boolean, change: DialogChange) => void;
    onSettled?: (open: boolean) => void;
}): JSX.Element {
    return (
        <Root
            onOpenChange={(open, d) => props.onOpenChange?.(open, { reason: REASONS[d.reason] ?? 'other', value: d.returnValue })}
            onOpenChangeComplete={(open) => props.onSettled?.(open)}
        >
            <DialogTrigger class="ui-button" data-ui="dialog-opener">{props.trigger}</DialogTrigger>
            <DialogBackdrop class="ui-backdrop" />
            <DialogContent class="ui-dialog" data-ui="dialog">
                <DialogTitle class="ui-dialog-title">{props.title}</DialogTitle>
                {props.description ? <DialogDescription class="ui-dialog-description">{props.description}</DialogDescription> : null}
                {props.children}
                <DialogClose class="ui-icon-button ui-dialog-x" data-ui="dialog-close" aria-label={props.closeLabel}>
                    <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><path d="M18 6 6 18M6 6l12 12" /></svg>
                </DialogClose>
            </DialogContent>
        </Root>
    );
}

/** A button inside a `Dialog` that closes it; `value` reaches `onOpenChange` as the close's `value`. */
export function DialogButton(props: { children: JSX.Element; value?: string; primary?: boolean }): JSX.Element {
    return (
        <DialogClose class={props.primary ? 'ui-button ui-primary' : 'ui-button'} value={props.value}>
            {props.children}
        </DialogClose>
    );
}
