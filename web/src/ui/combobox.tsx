/**
 * A combobox whose options a loader answers as the user types. The only file
 * that imports UI SDK's combobox: pages see these props, never UI SDK's.
 *
 * The text is a query, not a value: closing the list without a choice (Escape,
 * Tab, a press outside) puts back the chosen label, or nothing. Emptying the text
 * chooses nobody; Escape then undoes that edit, bringing back the label and the
 * value together, while Tab or a press outside leaves both empty. While the text
 * is the chosen label, the list holds the chosen option alone, highlighted, so
 * reopening it without typing matches the text and makes no request.
 *
 * The trigger button keeps focus in the input however it is pressed (UI SDK moves
 * a screen reader's press into the list, which for an editable combobox lands
 * outside it), and selects the chosen label so typing replaces it. With nothing
 * typed, the open list says what to type.
 *
 * Ported from the stage 0 spike, whose checks it passed (docs/web-ui-sdk.md). `data-ui` marks the parts for
 * tests; they are the wrapper's, and stay the same whatever library is
 * underneath.
 */
import { createSignal, For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { useAsyncOptions } from '@ui-sdk/solid/async-options';
import {
    createComboboxController,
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
import { ScrollBar } from './scrollbar';
import './ui.css';

export type Option = { value: string; label: string; hint?: string };

/** The words a combobox says. The app fills them from the catalog. */
export type AsyncComboboxText = {
    loading: string;
    failed: string;
    count: (n: number) => string;
    empty: (query: string) => string;
    /** Shown in the open list while too little is typed to search. */
    prompt: string;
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
    const min = () => props.minLength ?? 1;
    const options = useAsyncOptions<Option>((q, { signal }) => props.load(q, signal), {
        debounce: 150,
        minLength: min(),
    });
    const [chosen, setChosen] = createSignal<Option | null>(null);
    /** The last option chosen: emptying the text chooses nobody, and Escape gives UI SDK's value back. */
    let last: Option | null = null;
    const controller = createComboboxController<string>();
    let input: HTMLInputElement | undefined;
    /** Whether the text is what the user typed (true) or what the combobox put back (the chosen label, or nothing). */
    const [typing, setTyping] = createSignal(false);
    const items = () => (typing() ? options.items : chosen() ? [chosen()!] : []);
    const failed = () => typing() && options.status === 'error';
    return (
        <Combobox
            items={items()}
            filter={false}
            status={typing() ? options.status : 'idle'}
            // "always": reopening highlights the chosen option; while typing, the first match.
            autoHighlight="always"
            name={props.name}
            controller={controller}
            onOpenChange={(open, d) => {
                if (!open || d.reason !== 'trigger-press') return;
                if (d.source === 'virtual') {
                    // UI SDK takes a press with no pointer or key behind it for a screen reader's and moves focus
                    // into the list. An editable combobox keeps focus in its input, so open it from here instead.
                    d.cancel();
                    queueMicrotask(() => controller.setOpen(true, { reason: 'trigger-press' }));
                    return;
                }
                // The text is the chosen label (or nothing): select it, so typing replaces it.
                if (!typing()) queueMicrotask(() => { input?.focus({ preventScroll: true }); input?.select(); });
            }}
            // Only typing searches: choosing an option or closing the list also sets the text, and that needs no request.
            onQueryChange={(q, d) => {
                setTyping(d.reason === 'input-change');
                if (d.reason === 'input-change') options.setQuery(q);
            }}
            onValueChange={(v) => {
                // The loaded options first: the text may already have been put back to a label when this runs.
                // Escape after emptying the text gives back the value that was cleared, which only `last` still knows.
                const o = v === null ? null : (options.items.find((x) => x.value === v) ?? (last?.value === v ? last : null));
                if (o) last = o;
                setChosen(o);
                props.onChange?.(o);
            }}
        >
            <div class="ui-field" id={props.id}>
                <ComboboxLabel class="ui-label">{props.label}</ComboboxLabel>
                <div class="ui-row">
                    <ComboboxInput ref={(el: HTMLInputElement) => (input = el)} class="ui-input" data-ui="combobox-input" placeholder={props.placeholder} />
                    <ComboboxTrigger class="button ghost icon small" data-ui="combobox-trigger" aria-label={props.text.show}>
                        <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><path d="m6 9 6 6 6-6" /></svg>
                    </ComboboxTrigger>
                </div>
            </div>
            <ComboboxContent class="ui-popup" data-ui="combobox-popup" sideOffset={4}>
                {/* One message at a time: with no match (or too little typed) the empty part speaks and the status is silent. */}
                <ComboboxStatus class="ui-status" data-ui="combobox-status">
                    {(s) => (failed() ? props.text.failed : s.loading ? props.text.loading : s.count > 0 ? props.text.count(s.count) : '')}
                </ComboboxStatus>
                <ComboboxEmpty class="ui-empty" data-ui="combobox-empty">
                    {(s) => (!s.empty || s.loading || failed() ? null : s.query.length >= min() ? props.text.empty(s.query) : props.text.prompt)}
                </ComboboxEmpty>
                <ComboboxList class="ui-list" data-ui="combobox-list">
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
                <ScrollBar />
            </ComboboxContent>
        </Combobox>
    );
}
