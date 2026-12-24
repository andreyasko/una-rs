/**
 * The section header's Search on a page whose list the address may search (`searchable`, docs/list-navigation.md):
 * a field in the button's place that narrows the list as it is typed in, together with its category, tab and Display
 * options. The words are `q` in the address, so a link, Back and a reload show the same search; they are no part of a
 * view, so Display neither counts nor resets them and a saved view doesn't keep them.
 */
import { createEffect, createMemo, createUniqueId, onCleanup, onSettled } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { navigate } from '../app/router';
import { clean, MAX_LENGTH, searchable } from '../search/routes';
import { SearchIcon, XIcon, type ViewsBlock } from './views';

/** How long the typing rests before the list is asked for. */
const REST_MS = 250;

/** The words the list `block` was asked for with, as its own answer says. */
export const wordsOf = (block: { endpoint?: string | null } | null | undefined): string => new URLSearchParams(block?.endpoint?.split('?')[1] ?? '').get('q') ?? '';

/** `search`, an address's query, with the words `q` in place of its own. */
export function withWords(search: string, q: string): string {
    const query = new URLSearchParams(search);
    if (q) query.set('q', q);
    else query.delete('q');
    return query.toString();
}

/**
 * `q`, the address's words, and `path`, the page's path; `size`, the header's buttons'; `focus`, whether the reader
 * opened it (rather than an address with words in it); `open` keeps it while they type, whatever the address has;
 * `quiet`, where the list shown isn't `list` and says itself what was found;
 * `close` puts the button back, and focus on it when the reader closed the field by it.
 */
export function ListSearch(props: { q: string; path: string; list: ViewsBlock; size: 'small' | 'mini'; focus: boolean; quiet?: boolean; open: () => void; close: (refocus: boolean) => void }): JSX.Element {
    const id = createUniqueId();
    let input: HTMLInputElement | undefined;
    let form: HTMLFormElement | undefined;
    let timer: ReturnType<typeof setTimeout> | undefined;
    /** The words the address has from here: any others in it came from elsewhere (Back, a link), and the field takes them. */
    let sent = '';
    onCleanup(() => clearTimeout(timer));

    createEffect(
        () => props.q,
        (q) => {
            if (q === sent) return;
            clearTimeout(timer);
            sent = q;
            if (input && clean(input.value) !== q) input.value = q;
            // Cleared from elsewhere (a link to the section): a button again.
            if (!q && !form?.contains(document.activeElement)) queueMicrotask(() => props.close(false));
        },
    );
    onSettled(() => {
        if (props.focus) input?.focus();
    });

    /** Shows the list searched for `words`: fewer than two characters are none, as una-rs takes no fewer. */
    const search = (words: string) => {
        clearTimeout(timer);
        // The page is being left, and is shown until the next one comes: its words aren't that one's.
        if (location.pathname !== props.path) return;
        const q = searchable(words) ? clean(words) : '';
        if (q === sent) return;
        sent = q;
        const query = withWords(location.search, q);
        // In place, as a filter's change is: Back leaves the list. Its first rows are what was found, so from its top.
        navigate(location.pathname + (query ? `?${query}` : ''), { replace: true });
    };
    const clear = () => {
        if (input) input.value = '';
        search('');
        props.close(true);
    };

    /** What the search found, for a screen reader, once the list answers for the words in the address. */
    const said = createMemo(() => {
        const page = props.list.data as { items?: unknown[]; next_cursor?: string | null } | null | undefined;
        if (props.quiet || !props.q || wordsOf(props.list) !== clean(props.q) || !page?.items) return '';
        const count = page.items.length;
        return count ? t(page.next_cursor ? 'web.lists.search.found_over' : 'web.lists.search.found', { count }) : t('web.search.none_here', { query: clean(props.q) });
    });

    return (
        <form
            ref={(el: HTMLFormElement) => (form = el)}
            role="search"
            class="page-head-search"
            data-ui="list-search"
            onSubmit={(e: SubmitEvent) => {
                e.preventDefault();
                search(input?.value ?? '');
            }}
            onFocusOut={(e: FocusEvent) => {
                // Left with nothing in it, it is a button again. Another window taking the focus isn't leaving it.
                if (document.hasFocus() && !form?.contains(e.relatedTarget as Node | null) && !input?.value.trim()) props.close(false);
            }}
        >
            <label class="visually-hidden" for={id}>
                {t('web.lists.search')}
            </label>
            <SearchIcon />
            <input
                ref={(el: HTMLInputElement) => {
                    input = el;
                    sent = el.value = props.q;
                }}
                id={id}
                class={`ui-input ${props.size}`}
                type="search"
                name="q"
                autocomplete="off"
                enterkeyhint="search"
                maxlength={MAX_LENGTH}
                placeholder={t('web.lists.search')}
                data-ui="list-search-field"
                onInput={(e) => {
                    const words = e.currentTarget.value;
                    props.open();
                    clearTimeout(timer);
                    timer = setTimeout(() => search(words), REST_MS);
                }}
                onKeyDown={(e) => {
                    if (e.key !== 'Escape' || e.isComposing) return;
                    e.preventDefault();
                    clear();
                }}
            />
            <button type="button" class="button ghost mini icon" aria-label={t('web.lists.search.clear')} title={t('web.lists.search.clear')} data-ui="list-search-clear" onClick={clear}>
                <XIcon />
            </button>
            <p class="visually-hidden" role="status" aria-live="polite" data-ui="list-search-status">
                {said()}
            </p>
        </form>
    );
}
