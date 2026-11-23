/**
 * A list of people, as a profile's connections and the People page show
 * them: each a link to the profile with its picture, name and handle, and
 * a line of its own (since when they are connected). Shared by
 * sections.tsx and people.tsx.
 */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Face } from '../member/parts';
import type { Profile } from './api';

export function PeopleList(props: { people: { profile: Profile; note?: string | null }[]; label?: string }): JSX.Element {
    return (
        <ul class="people-list" data-ui="people-list" aria-label={props.label}>
            <For each={props.people}>
                {(row) => (
                    <li class="person" data-ui="person" data-id={row.profile.id}>
                        <Face p={row.profile} />
                        <span class="person-words">
                            <a class="person-name" href={row.profile.kind === 'group' ? `/groups/${row.profile.id}` : `/profiles/${row.profile.id}`}>
                                {row.profile.display_name}
                            </a>
                            <Show when={row.profile.handle}>
                                <span class="handle">@{row.profile.handle}</span>
                            </Show>
                            <Show when={row.note}>
                                <span class="muted person-note">{row.note}</span>
                            </Show>
                        </span>
                    </li>
                )}
            </For>
        </ul>
    );
}
