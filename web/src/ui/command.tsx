/**
 * The command palette: UI SDK's command in a dialog. The only file that
 * imports UI SDK's command. The search field is a combobox over a listbox
 * (`aria-activedescendant`, arrows, Home and End, Enter runs the
 * highlighted command); the dialog traps focus, closes on Escape (once the
 * field is empty) or a press outside, and gives focus back to `finalFocus`.
 *
 * Commands come in sections. Local ones are filtered and ranked as the
 * person types (`score`: each word in the label, best at a word's start,
 * else in a keyword); ones marked `found` came from a search the app made
 * with the same words and are kept as the server ranked them. The status line, polite, says when a search runs or
 * failed and how many matched; the empty part says nothing matched.
 * `data-ui` marks the parts for tests: `palette`, `palette-input`,
 * `palette-item` with `data-value`, `palette-status`, `palette-empty`.
 */
import { createEffect, createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import {
    Command,
    CommandEmpty,
    CommandGroup,
    CommandGroupLabel,
    CommandInput,
    CommandItem,
    CommandItemIcon,
    CommandItemText,
    CommandList,
    CommandStatus,
} from '@ui-sdk/solid/command';
import { Dialog as Root, DialogBackdrop, DialogContent, DialogTitle } from '@ui-sdk/solid/dialog';
import { ScrollBar } from './scrollbar';
import './ui.css';

export type CommandEntry = { value: string; label: string; hint?: string; keywords?: string[]; icon?: () => JSX.Element; found?: boolean };
export type CommandSection = { label: string; items: CommandEntry[] };

/** The words a palette says. The app fills them from the catalog. */
export type CommandText = {
    title: string;
    input: string;
    placeholder: string;
    searching: string;
    failed: string;
    /** Under the field, while what is typed is too short to search. */
    prompt: string;
    count: (n: number) => string;
    empty: (query: string) => string;
    pending: string;
};

/**
 * How well a local command matches what is typed: every word must start a
 * word of its label (best), be inside it, or be inside a keyword. Letters
 * apart don't match: with hundreds of settings, "pass" is the password's
 * settings, not every label holding p, a and s in order.
 */
export function score(item: { label: string; keywords?: string[] }, query: string): number {
    const label = item.label.toLocaleLowerCase();
    const keywords = (item.keywords ?? []).join(' ').toLocaleLowerCase();
    let total = 0;
    for (const word of query.toLocaleLowerCase().split(/\s+/).filter(Boolean)) {
        const at = label.indexOf(word);
        const s = at === 0 ? 4 : at > 0 && /[\s\-_/(«“]/.test(label[at - 1]!) ? 3 : at > 0 ? 2 : keywords.includes(word) ? 1 : 0;
        if (s === 0) return 0;
        total += s;
    }
    return total;
}

export function CommandPalette(props: {
    open: boolean;
    onOpenChange: (open: boolean) => void;
    finalFocus?: Element | null;
    sections: CommandSection[];
    text: CommandText;
    onQuery?: (query: string) => void;
    status?: 'idle' | 'loading' | 'error';
    /** Whether what is typed is long enough for the searches. */
    searchable: (query: string) => boolean;
    /** What was typed before the field could take it (the palette's code was coming): the field takes it as it comes. */
    typed?: string;
    onRun: (value: string) => unknown;
}): JSX.Element {
    const found = new Set<string>();
    // The words typed, held here: each opening starts empty.
    const [query, setQuery] = createSignal('');
    createEffect(
        () => props.open,
        (open) => {
            if (!open || !query()) return;
            setQuery('');
            props.onQuery?.('');
        },
    );
    createEffect(
        () => props.typed ?? '',
        (typed) => {
            if (!typed) return;
            setQuery(typed);
            props.onQuery?.(typed);
        },
    );
    const filter = (item: { value: string; label: string; keywords?: string[] }, q: string) => (found.has(item.value) ? 1 : score(item, q));
    // Best first within each section: UI SDK keeps composed commands in their order.
    const ranked = (items: CommandEntry[]) => (query().trim() ? [...items].sort((a, b) => (b.found ? 0 : score(b, query())) - (a.found ? 0 : score(a, query()))) : items);
    const focusBack = () => (props.finalFocus instanceof HTMLElement && props.finalFocus.isConnected ? props.finalFocus : undefined);
    return (
        <Root open={props.open} onOpenChange={(open) => props.onOpenChange(open)}>
            <DialogBackdrop class="ui-backdrop" />
            <DialogContent class="ui-dialog ui-palette" data-ui="palette" initialFocus="[data-ui='palette-input']" finalFocus={focusBack()}>
                <DialogTitle class="visually-hidden">{props.text.title}</DialogTitle>
                <Command class="ui-palette-body" query={query()} filter={filter} status={props.status ?? 'idle'} loop autoHighlight pendingAnnouncement={props.text.pending} onQueryChange={(q) => {
                        setQuery(q);
                        props.onQuery?.(q);
                    }} onAction={(v) => props.onRun(v)}>
                    <div class="ui-palette-search">
                        <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true">
                            <path d="m21 21-4.3-4.3M4 11a7 7 0 1 0 14 0 7 7 0 1 0-14 0" />
                        </svg>
                        <CommandInput class="ui-palette-input" data-ui="palette-input" aria-label={props.text.input} placeholder={props.text.placeholder} />
                    </div>
                    {/* One message at a time: the search's state, else how many matched; nothing matched is the empty part's. */}
                    <CommandStatus class="ui-status" data-ui="palette-status">
                        {(s) => (s.loading ? props.text.searching : props.status === 'error' ? props.text.failed : s.count > 0 && query() ? props.text.count(s.count) : '')}
                    </CommandStatus>
                    <CommandEmpty class="ui-empty" data-ui="palette-empty">
                        {(s) => (s.empty && !s.loading ? (props.searchable(s.query) || !s.query ? props.text.empty(s.query) : props.text.prompt) : null)}
                    </CommandEmpty>
                    <CommandList class="ui-palette-list" data-ui="palette-list">
                        <For each={props.sections.filter((s) => s.items.length > 0)}>
                            {(section) => (
                                <CommandGroup class="ui-palette-group">
                                    <CommandGroupLabel class="ui-menu-label">{section.label}</CommandGroupLabel>
                                    <For each={ranked(section.items)}>
                                        {(item) => {
                                            if (item.found) found.add(item.value);
                                            return (
                                                <CommandItem class="ui-option ui-palette-item" data-ui="palette-item" data-value={item.value} value={item.value} label={item.label} keywords={item.keywords}>
                                                    <Show when={item.icon}>{(icon) => <CommandItemIcon class="ui-palette-icon">{icon()()}</CommandItemIcon>}</Show>
                                                    <CommandItemText class="ui-palette-text">{item.label}</CommandItemText>
                                                    {item.hint ? <small>{item.hint}</small> : null}
                                                </CommandItem>
                                            );
                                        }}
                                    </For>
                                </CommandGroup>
                            )}
                        </For>
                        <ScrollBar />
                    </CommandList>
                </Command>
            </DialogContent>
        </Root>
    );
}
