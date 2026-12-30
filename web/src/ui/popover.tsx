/**
 * A popover: a non-modal dialog by a button, for a few settings or details
 * that don't need a page (the display settings in the top bar). The only
 * file that imports UI SDK's popover: Escape and an outside press close it,
 * focus goes in on open and back to the button on close.
 *
 * `data-ui` marks the parts for tests: `popover-trigger`, `popover`; with
 * `ui="bell"`, `bell-trigger` and `bell`, so a page with two popovers can
 * tell them apart. `wide` gives it room for a list. `api` hands the opener
 * a way to close it (a link inside was followed), and `onOpenChange` says
 * when it opens or closes.
 */
import { onSettled } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { createPopoverController, Popover as Root, PopoverContent, PopoverTitle, PopoverTrigger } from '@ui-sdk/solid/popover';
import { BESIDE } from './beside';
import { ScrollBar } from './scrollbar';
import './ui.css';

export function Popover(props: {
    trigger: JSX.Element;
    /** The button's name when its content doesn't say it. */
    label?: string;
    /** A hover label for a button drawn as its icon alone (as `Segmented`'s `iconOnly` does). */
    tip?: string;
    title: string;
    children: JSX.Element;
    openOnMount?: boolean;
    triggerClass?: string;
    ui?: string;
    wide?: boolean;
    onOpenChange?: (open: boolean) => void;
    api?: (api: { close: () => void }) => void;
    /** Where it opens: under its button (the default), above it, or beside it at its end, as from a sidebar's row. */
    side?: 'bottom' | 'top' | 'end';
    align?: 'start' | 'end';
}): JSX.Element {
    const controller = createPopoverController();
    props.api?.({ close: () => void controller.close() });
    onSettled(() => {
        if (props.openOnMount) void controller.open();
    });
    return (
        <Root controller={controller} onOpenChange={(open) => props.onOpenChange?.(open)}>
            <PopoverTrigger class={props.triggerClass ?? 'ui-button'} data-ui={`${props.ui ?? 'popover'}-trigger`} aria-label={props.label} title={props.tip}>
                {props.trigger}
            </PopoverTrigger>
            <PopoverContent class={props.wide ? 'ui-popup ui-popover wide' : 'ui-popup ui-popover'} data-ui={props.ui ?? 'popover'} sideOffset={props.side === 'end' ? BESIDE : 6} side={props.side ?? 'bottom'} align={props.align ?? 'end'}>
                <PopoverTitle class="ui-popover-title">{props.title}</PopoverTitle>
                {props.children}
                <ScrollBar />
            </PopoverContent>
        </Root>
    );
}
