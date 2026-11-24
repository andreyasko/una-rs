/**
 * The people picker of a new conversation and of a group's Add people
 * (docs/web-member-messenger.md, "Starting a conversation", "Details"): a
 * field that finds people from two characters (`/search/profiles`), a
 * listbox under it worked by the arrow keys and Enter, and each one chosen
 * a chip with Remove; Backspace in the empty field takes the last chip off.
 * Groups and those `skip` names (the viewer, a group's members) aren't
 * offered.
 */
import { createSignal, For, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Profile } from '../app/api';
import { t } from '../app/i18n';
import * as api from './api';
import { Face } from './parts';

export function PeoplePicker(props: {
    /** The field's id; its listbox is `{id}-found`. */
    id: string;
    label: string;
    chosen: Profile[];
    onChange: (chosen: Profile[]) => void;
    /** Who isn't offered: the viewer, a group's members. */
    skip?: () => ReadonlySet<string>;
}): JSX.Element {
    const [query, setQuery] = createSignal('');
    const [found, setFound] = createSignal<Profile[]>([]);
    const [active, setActive] = createSignal(0);
    let asked = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    onCleanup(() => clearTimeout(timer));
    const field = () => document.getElementById(props.id);

    const look = (q: string) => {
        setQuery(q);
        clearTimeout(timer);
        const mine = ++asked;
        if (q.trim().length < 2) {
            setFound([]);
            return;
        }
        timer = setTimeout(() => {
            api.people(q.trim()).then(
                (list) => {
                    if (mine !== asked) return;
                    const taken = new Set([...props.chosen.map((p) => p.id), ...(props.skip?.() ?? [])]);
                    setFound(list.filter((p) => !taken.has(p.id) && p.kind !== 'group'));
                    setActive(0);
                },
                () => mine === asked && setFound([]),
            );
        }, 200);
    };
    const choose = (p: Profile) => {
        props.onChange([...props.chosen, p]);
        setFound([]);
        setQuery('');
        asked++;
        field()?.focus();
    };
    const unchoose = (p: Profile) => {
        props.onChange(props.chosen.filter((x) => x.id !== p.id));
        field()?.focus();
    };
    const keydown = (e: KeyboardEvent) => {
        if (!found().length) {
            if (e.key === 'Backspace' && !query() && props.chosen.length) unchoose(props.chosen[props.chosen.length - 1]!);
            return;
        }
        if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
            e.preventDefault();
            setActive((active() + (e.key === 'ArrowDown' ? 1 : found().length - 1)) % found().length);
        } else if (e.key === 'Enter') {
            e.preventDefault();
            choose(found()[active()]!);
        } else if (e.key === 'Escape') {
            e.stopPropagation();
            setFound([]);
        }
    };

    return (
        <div class="new-to">
            <label class="ui-label" for={props.id}>
                {props.label}
            </label>
            <div class="new-chips">
                <For each={props.chosen}>
                    {(p) => (
                        <span class="chip new-chip" data-ui="new-chip" data-id={p.id}>
                            <Face p={p} size="small" />
                            {p.display_name}
                            <button type="button" class="chip-x" aria-label={t('web.messages.to_remove', { name: p.display_name })} onClick={() => unchoose(p)}>
                                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
                                    <path d="M18 6 6 18M6 6l12 12" />
                                </svg>
                            </button>
                        </span>
                    )}
                </For>
                <input
                    id={props.id}
                    class="ui-input"
                    data-ui="new-to"
                    autocomplete="off"
                    role="combobox"
                    aria-expanded={found().length ? 'true' : 'false'}
                    aria-controls={`${props.id}-found`}
                    aria-activedescendant={found().length ? `${props.id}-found-${active()}` : undefined}
                    placeholder={t('web.messages.to_placeholder')}
                    value={query()}
                    onInput={(e) => look(e.currentTarget.value)}
                    onKeyDown={keydown}
                />
            </div>
            <Show when={found().length}>
                <ul class="new-found" id={`${props.id}-found`} role="listbox" aria-label={props.label} data-ui="new-found">
                    <For each={found()}>
                        {(p, i) => (
                            <li id={`${props.id}-found-${i()}`} role="option" aria-selected={active() === i() ? 'true' : 'false'} data-id={p.id} onMouseDown={(e) => e.preventDefault()} onClick={() => choose(p)}>
                                <Face p={p} size="small" />
                                <span>{p.display_name}</span>
                                <Show when={p.handle}>
                                    <small class="muted">@{p.handle}</small>
                                </Show>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </div>
    );
}
