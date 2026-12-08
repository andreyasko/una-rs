/**
 * Instant on/off setting toggle wrapping `@ui-sdk/solid/switch` and `field`.
 */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Field, FieldDescription, FieldLabel } from '@ui-sdk/solid/field';
import { Switch as Root, SwitchThumb } from '@ui-sdk/solid/switch';
import './ui.css';

export function InlineSwitch(props: {
    label: string;
    checked: boolean;
    disabled?: boolean;
    ui?: string;
    confirm?: string;
    onChange: (checked: boolean) => void;
}): JSX.Element {
    return (
        <Root
            class="ui-switch"
            data-ui={props.ui ?? 'switch'}
            data-agent-confirm={props.confirm}
            checked={props.checked}
            disabled={props.disabled}
            aria-label={props.label}
            onCheckedChange={(checked) => props.onChange(checked)}
        >
            <SwitchThumb class="ui-switch-thumb" />
        </Root>
    );
}

export function SwitchField(props: {
    label: string;
    description?: string;
    checked?: boolean;
    defaultChecked?: boolean;
    disabled?: boolean;
    confirm?: string;
    onCheckedChange?: (checked: boolean, source: string) => void;
}): JSX.Element {
    return (
        <Field class="ui-switch-row" data-ui="switch-field" data-agent-confirm={props.confirm}>
            <div class="ui-switch-copy">
                <FieldLabel class="ui-switch-label">{props.label}</FieldLabel>
                <Show when={props.description}>{(d) => <FieldDescription class="ui-switch-desc">{d()}</FieldDescription>}</Show>
            </div>
            <Root
                class="ui-switch"
                data-ui="switch"
                checked={props.checked}
                defaultChecked={props.defaultChecked}
                disabled={props.disabled}
                onCheckedChange={(checked, d) => props.onCheckedChange?.(checked, d.source)}
            >
                <SwitchThumb class="ui-switch-thumb" />
            </Root>
        </Field>
    );
}
