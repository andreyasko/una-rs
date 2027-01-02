/**
 * Radio card group (`@ui-sdk/solid/radio`) and multi-select chip toggle group
 * (`@ui-sdk/solid/toggle`). Both participate in `@ui-sdk/solid/agent` and
 * WebMCP (`snapshot`, `query`, `act`) with one tab stop and arrow-key roving
 * focus mirrored in RTL.
 */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Radio, RadioGroup } from '@ui-sdk/solid/radio';
import { Toggle, ToggleGroup } from '@ui-sdk/solid/toggle';
import './ui.css';

export type RadioCardOption<T extends string> = {
    value: T;
    label: string;
    hint?: string;
    visual?: () => JSX.Element;
    disabled?: boolean;
};

export function RadioCards<T extends string>(props: {
    label: string;
    value: T;
    options: RadioCardOption<T>[];
    disabled?: boolean;
    columns?: 4 | 5;
    /** The pictures alone, a control's square each; their labels are said and shown as a tooltip. */
    icons?: boolean;
    ui?: string;
    onValueChange: (value: T) => void;
}): JSX.Element {
    return (
        <RadioGroup<T>
            class="ui-radio-cards"
            data-columns={props.icons ? 'icons' : (props.columns ?? 4)}
            data-ui={props.ui ?? 'radio-cards'}
            aria-label={props.label}
            value={props.value}
            disabled={props.disabled}
            onValueChange={(v) => {
                if (v) props.onValueChange(v);
            }}
        >
            <For each={props.options}>
                {(opt) => (
                    <Radio
                        class="ui-radio-card"
                        value={opt.value}
                        disabled={opt.disabled}
                        aria-label={opt.hint ? `${opt.label} (${opt.hint})` : opt.label}
                        title={props.icons ? opt.label : undefined}
                        data-ui={props.ui ? `${props.ui}-option` : 'radio-card'}
                        data-value={opt.value}
                    >
                        <Show when={opt.visual}>{(v) => v()()}</Show>
                        <Show when={!props.icons}>
                            <span class="ui-radio-card-label">{opt.label}</span>
                        </Show>
                        <Show when={opt.hint}>{(h) => <span class="ui-radio-card-hint">{h()}</span>}</Show>
                    </Radio>
                )}
            </For>
        </RadioGroup>
    );
}

export type ChipToggleOption<T extends string> = {
    value: T;
    label: string;
    disabled?: boolean;
};

export function ChipToggleGroup<T extends string>(props: {
    label: string;
    value: T[];
    options: ChipToggleOption<T>[];
    disabled?: boolean;
    ui?: string;
    onValueChange: (values: T[]) => void;
}): JSX.Element {
    return (
        <ToggleGroup<T>
            class="ui-chip-toggle-group"
            data-ui={props.ui ?? 'chip-toggle-group'}
            aria-label={props.label}
            multiple
            value={props.value}
            disabled={props.disabled}
            onValueChange={(values) => props.onValueChange(values)}
        >
            <For each={props.options}>
                {(opt) => (
                    <Toggle
                        class="button chip"
                        value={opt.value}
                        disabled={opt.disabled}
                        data-ui={props.ui ? `${props.ui}-option` : 'chip-toggle'}
                        data-value={opt.value}
                    >
                        {opt.label}
                    </Toggle>
                )}
            </For>
        </ToggleGroup>
    );
}
