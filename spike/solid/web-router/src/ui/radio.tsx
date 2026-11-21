/**
 * One choice of a few, moved with the arrow keys (mirrored in right-to-left
 * text). The only file that imports UI SDK's radio group.
 */
import { createUniqueId, For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Radio, RadioGroup, RadioIndicator } from '@ui-sdk/solid/radio';

export function Choice(props: {
    label: string;
    options: { value: string; label: string }[];
    value?: string;
    defaultValue?: string;
    onChange?: (value: string) => void;
    name?: string;
}): JSX.Element {
    const id = createUniqueId();
    return (
        <div class="ui-field">
            <span class="ui-label" id={id}>{props.label}</span>
            <RadioGroup
                class="ui-choice"
                aria-labelledby={id}
                name={props.name}
                defaultValue={props.defaultValue}
                onValueChange={(v) => props.onChange?.(v as string)}
            >
                <For each={props.options}>
                    {(o) => (
                        <label class="ui-choice-option">
                            <Radio class="ui-radio" value={o.value}>
                                <RadioIndicator class="ui-radio-dot" />
                            </Radio>
                            {o.label}
                        </label>
                    )}
                </For>
            </RadioGroup>
        </div>
    );
}
