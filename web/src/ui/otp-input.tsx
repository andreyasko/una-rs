/**
 * One-time verification / 2FA code field wrapping `@ui-sdk/solid/otp-input`.
 *
 * Uses one real native `<input autocomplete="one-time-code">` behind the slots
 * so paste, autofill and undo work naturally, and the agent bridge automatically
 * redacts its value as `"[redacted]"`.
 */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Field, FieldDescription, FieldLabel } from '@ui-sdk/solid/field';
import { OTPInput, OTPInputGroup, OTPInputSeparator, OTPInputSlot } from '@ui-sdk/solid/otp-input';
import './ui.css';

export function OtpField(props: {
    label: string;
    description?: string;
    length?: 4 | 6;
    value?: string;
    defaultValue?: string;
    onValueChange?: (value: string, source: string) => void;
}): JSX.Element {
    const len = () => props.length ?? 6;
    return (
        <Field class="ui-field" data-ui="otp-field">
            <FieldLabel class="ui-label">{props.label}</FieldLabel>
            <OTPInput
                class="ui-otp"
                data-ui="otp"
                maxLength={len()}
                value={props.value}
                defaultValue={props.defaultValue}
                onValueChange={(v, d) => props.onValueChange?.(v, d.source)}
            >
                <Show
                    when={len() === 6}
                    fallback={
                        <OTPInputGroup class="ui-otp-group">
                            <For each={[0, 1, 2, 3]}>{(i) => <OTPInputSlot class="ui-otp-slot" index={i} />}</For>
                        </OTPInputGroup>
                    }
                >
                    <OTPInputGroup class="ui-otp-group">
                        <For each={[0, 1, 2]}>{(i) => <OTPInputSlot class="ui-otp-slot" index={i} />}</For>
                    </OTPInputGroup>
                    <OTPInputSeparator class="ui-otp-sep" aria-hidden="true">
                        –
                    </OTPInputSeparator>
                    <OTPInputGroup class="ui-otp-group">
                        <For each={[3, 4, 5]}>{(i) => <OTPInputSlot class="ui-otp-slot" index={i} />}</For>
                    </OTPInputGroup>
                </Show>
            </OTPInput>
            <Show when={props.description}>{(d) => <FieldDescription class="ui-switch-desc">{d()}</FieldDescription>}</Show>
        </Field>
    );
}
