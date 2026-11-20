/**
 * A combobox whose options a loader answers as the user types. The only file
 * that imports UI SDK's combobox: pages see these props, never UI SDK's.
 */
import { For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { useAsyncOptions } from '@ui-sdk/solid/async-options';
import {
    Combobox,
    ComboboxContent,
    ComboboxEmpty,
    ComboboxInput,
    ComboboxItem,
    ComboboxLabel,
    ComboboxList,
    ComboboxStatus,
    ComboboxTrigger,
} from '@ui-sdk/solid/combobox';

export type Option = { value: string; label: string; hint?: string };

/** The words a combobox says. The app fills them from the catalog. */
export type AsyncComboboxText = {
    loading: string;
    failed: string;
    count: (n: number) => string;
    empty: (query: string) => string;
    show: string;
};

export function AsyncCombobox(props: {
    label: string;
    placeholder?: string;
    /** Answers the options for `query`; pass `signal` on to `fetch`. */
    load: (query: string, signal: AbortSignal) => Promise<Option[]>;
    onChange?: (value: Option | null) => void;
    text: AsyncComboboxText;
    /** Characters needed before anything loads. */
    minLength?: number;
    name?: string;
    id?: string;
}): JSX.Element {
    const options = useAsyncOptions<Option>((q, { signal }) => props.load(q, signal), {
        debounce: 150,
        minLength: props.minLength ?? 1,
    });
    return (
        <Combobox
            items={options.items}
            filter={false}
            status={options.status}
            autoHighlight
            name={props.name}
            // Only typing searches: choosing an option also sets the text, to its label, and that needs no request.
            onQueryChange={(q, d) => { if (d.reason === 'input-change') options.setQuery(q); }}
            onValueChange={(v) => props.onChange?.(options.items.find((o) => o.value === v) ?? null)}
        >
            <div class="ui-field" id={props.id}>
                <ComboboxLabel class="ui-label">{props.label}</ComboboxLabel>
                <div class="ui-row">
                    <ComboboxInput class="ui-input" placeholder={props.placeholder} />
                    <ComboboxTrigger class="ui-icon-button" aria-label={props.text.show}>
                        <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><path d="m6 9 6 6 6-6" /></svg>
                    </ComboboxTrigger>
                </div>
            </div>
            <ComboboxContent class="ui-popup" sideOffset={4}>
                <ComboboxStatus class="ui-status">
                    {(s) => (s.status === 'error' ? props.text.failed : s.loading ? props.text.loading : props.text.count(s.count))}
                </ComboboxStatus>
                <ComboboxEmpty class="ui-empty">{(s) => (s.empty && !s.loading ? props.text.empty(s.query) : null)}</ComboboxEmpty>
                <ComboboxList class="ui-list">
                    {(s) => (
                        <For each={s.items as Option[]}>
                            {(o) => (
                                <ComboboxItem class="ui-option" value={o.value} label={o.label}>
                                    <span>{o.label}</span>
                                    {o.hint ? <small>{o.hint}</small> : null}
                                </ComboboxItem>
                            )}
                        </For>
                    )}
                </ComboboxList>
            </ComboboxContent>
        </Combobox>
    );
}
