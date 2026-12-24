/**
 * Segmented control wrapping `@ui-sdk/solid/segmented-control`.
 *
 * One tab stop, arrow-key navigation (mirrored in RTL), sliding indicator, and
 * direct `setValue` action in the agent bridge.
 */
import { For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { SegmentedControl, SegmentedControlIndicator, SegmentedControlItem } from '@ui-sdk/solid/segmented-control';
import './ui.css';

export type SegmentedOption = { value: string; label: string; icon?: () => JSX.Element; disabled?: boolean; ui?: string };

export function Segmented(props: {
    label: string;
    options: SegmentedOption[];
    value?: string;
    defaultValue?: string;
    ui?: string;
    /** Draws each option as its icon alone; its label stays its accessible name and its tooltip. */
    iconOnly?: boolean;
    onValueChange?: (value: string, source: string) => void;
}): JSX.Element {
    return (
        <SegmentedControl
            class="ui-segmented"
            data-ui={props.ui ?? 'segmented'}
            aria-label={props.label}
            value={props.value}
            defaultValue={props.defaultValue}
            onValueChange={(v, d) => {
                if (v !== null) props.onValueChange?.(v, d.source);
            }}
        >
            <SegmentedControlIndicator class="ui-segmented-indicator" />
            <For each={props.options}>
                {(opt) => (
                    <SegmentedControlItem
                        class="ui-segmented-item"
                        value={opt.value}
                        disabled={opt.disabled}
                        data-ui={opt.ui}
                        data-icon-only={props.iconOnly && opt.icon ? '' : undefined}
                        title={props.iconOnly && opt.icon ? opt.label : undefined}
                    >
                        {opt.icon?.()}
                        <span class={props.iconOnly && opt.icon ? 'visually-hidden' : undefined}>{opt.label}</span>
                    </SegmentedControlItem>
                )}
            </For>
        </SegmentedControl>
    );
}
