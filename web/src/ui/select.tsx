/**
 * Custom select dropdown wrapping `@ui-sdk/solid/select`.
 *
 * Passes `items` to the root so labels resolve immediately and the agent bridge
 * (`agent.query({ within })`) can inspect available choices even while closed.
 */
import { For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import {
    Select as Root,
    SelectContent,
    SelectItem,
    SelectItemIndicator,
    SelectLabel,
    SelectTrigger,
    SelectValue,
} from '@ui-sdk/solid/select';
import { ScrollBar } from './scrollbar';
import './ui.css';

export type SelectOption = { value: string; label: string; disabled?: boolean };

export function SelectField(props: {
    label: string;
    options: SelectOption[];
    value?: string | null;
    defaultValue?: string;
    placeholder?: string;
    disabled?: boolean;
    confirm?: string;
    onValueChange?: (value: string | null, source: string) => void;
}): JSX.Element {
    return (
        <div class="ui-field" data-ui="select-field" data-agent-confirm={props.confirm}>
            <Root
                items={props.options}
                value={props.value}
                defaultValue={props.defaultValue}
                placeholder={props.placeholder}
                disabled={props.disabled}
                onValueChange={(v, d) => props.onValueChange?.(v, d.source)}
            >
                <SelectLabel class="ui-label">{props.label}</SelectLabel>
                <SelectTrigger class="button ui-select-trigger" data-ui="select-trigger">
                    <SelectValue class="ui-select-value" />
                    <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                        <path d="m6 9 6 6 6-6" />
                    </svg>
                </SelectTrigger>
                <SelectContent class="ui-popup ui-select-popup" data-ui="select-popup" sideOffset={6}>
                    <For each={props.options}>
                        {(opt) => (
                            <SelectItem class="ui-option" value={opt.value} disabled={opt.disabled}>
                                <span>{opt.label}</span>
                                <SelectItemIndicator class="ui-select-check">
                                    <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                                        <path d="M20 6 9 17l-5-5" />
                                    </svg>
                                </SelectItemIndicator>
                            </SelectItem>
                        )}
                    </For>
                    <ScrollBar />
                </SelectContent>
            </Root>
        </div>
    );
}
