/**
 * Hover/focus tooltip wrapping `@ui-sdk/solid/tooltip`.
 */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Tooltip, TooltipContent, TooltipShortcut, TooltipTrigger } from '@ui-sdk/solid/tooltip';
import './ui.css';

export function Tip(props: {
    text: string;
    shortcut?: string;
    side?: 'top' | 'bottom' | 'left' | 'right';
    triggerClass?: string;
    label?: string;
    children: JSX.Element;
    onClick?: () => void;
}): JSX.Element {
    return (
        <Tooltip shortcut={props.shortcut}>
            <TooltipTrigger class={props.triggerClass ?? 'button ghost small'} aria-label={props.label} onClick={() => props.onClick?.()}>
                {props.children}
            </TooltipTrigger>
            <TooltipContent class="ui-tooltip" side={props.side ?? 'top'} sideOffset={6}>
                <span>{props.text}</span>
                <Show when={props.shortcut}>
                    <TooltipShortcut class="ui-tooltip-kbd" />
                </Show>
            </TooltipContent>
        </Tooltip>
    );
}
