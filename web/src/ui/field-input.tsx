/**
 * Candidate wrappers for `@ui-sdk/solid/input`, `/toggle` and `/button` so the
 * showcase can compare UI SDK's agent-bridged basic controls side by side with
 * plain semantic HTML + `controls.css`.
 */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Button as SdkButton } from '@ui-sdk/solid/button';
import { Field, FieldDescription, FieldLabel } from '@ui-sdk/solid/field';
import { Input as SdkInput, InputClear, InputGroup } from '@ui-sdk/solid/input';
import { Toggle as SdkToggle } from '@ui-sdk/solid/toggle';
import { buttonClass, type ButtonSize, type ButtonSurface, type ButtonVariant } from './floating';
import './ui.css';

export function TextField(props: {
    label: string;
    description?: string;
    placeholder?: string;
    prefix?: string;
    value?: string;
    defaultValue?: string;
    secret?: boolean;
    hidden?: boolean;
    onValueChange?: (value: string, source: string) => void;
}): JSX.Element {
    return (
        <Field class="ui-field" data-ui="sdk-text-field" data-agent-secret={props.secret ? '' : undefined} data-agent-hidden={props.hidden ? '' : undefined}>
            <FieldLabel class="ui-label">{props.label}</FieldLabel>
            <InputGroup class="ui-input-group">
                <Show when={props.prefix}>{(p) => <span class="ui-input-affix">{p()}</span>}</Show>
                <SdkInput
                    class="ui-input-group-field"
                    value={props.value}
                    defaultValue={props.defaultValue}
                    placeholder={props.placeholder}
                    onValueChange={(v, d) => props.onValueChange?.(v, d.source)}
                />
                <InputClear class="button ghost icon small ui-input-clear" aria-label={`Clear ${props.label}`}>
                    <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                        <path d="M18 6 6 18M6 6l12 12" />
                    </svg>
                </InputClear>
            </InputGroup>
            <Show when={props.description}>{(d) => <FieldDescription class="ui-switch-desc">{d()}</FieldDescription>}</Show>
        </Field>
    );
}

export function ToggleBtn(props: {
    label: string;
    pressed?: boolean;
    defaultPressed?: boolean;
    variant?: 'chip' | 'secondary' | 'ghost';
    onPressedChange?: (pressed: boolean, source: string) => void;
    children: JSX.Element;
}): JSX.Element {
    const cls = () => (props.variant === 'chip' ? 'button chip' : props.variant === 'ghost' ? 'button ghost small' : 'button small');
    return (
        <SdkToggle
            class={cls()}
            aria-label={props.label}
            pressed={props.pressed}
            defaultPressed={props.defaultPressed}
            onPressedChange={(p, d) => props.onPressedChange?.(p, d.source)}
        >
            {props.children}
        </SdkToggle>
    );
}

export function ActionBtn(props: {
    variant?: Exclude<ButtonVariant, 'link'>;
    size?: ButtonSize | 'md';
    surface?: ButtonSurface;
    pill?: boolean;
    confirm?: string;
    onPress?: (source: string) => void;
    children: JSX.Element;
}): JSX.Element {
    const cls = () =>
        buttonClass({
            variant: props.variant,
            size: props.size === 'md' ? 'regular' : props.size,
            surface: props.surface,
            pill: props.pill,
        });
    return (
        <SdkButton class={cls()} data-agent-confirm={props.confirm} onClick={(_e, d) => props.onPress?.(d.source)}>
            {props.children}
        </SdkButton>
    );
}
