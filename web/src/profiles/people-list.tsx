/**
 * A list of people, as a profile's connections and the People page show
 * them: each a link to the profile with its picture, name and handle, a
 * line of its own (since when they are connected), and the actions una-rs
 * says its row offers the viewer (rows/actions.tsx, from the `profile_row`
 * menu Studio composes). Shared by sections.tsx and people.tsx.
 *
 * The rows are the list's own objects (`rows`), drawn through `view`, so a
 * row stays the same row, its actions where they were left, when a page
 * more comes in.
 */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Face } from '../member/parts';
import { RowActions } from '../rows/actions';
import type { RowAction } from '../rows/logic';
import type { Profile } from './api';

export type PersonRow = { profile: Profile; note?: string | null; actions?: RowAction[] };

export function PeopleList<R>(props: { rows: R[]; view: (row: R) => PersonRow; label?: string; onGone?: (row: R) => void }): JSX.Element {
    return (
        <ul class="people-list" data-ui="people-list" aria-label={props.label}>
            <For each={props.rows}>
                {(r) => {
                    const row = props.view(r);
                    return (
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
                            <Show when={row.actions?.length}>
                                <RowActions id={row.profile.id} name={row.profile.display_name} actions={row.actions} onGone={() => props.onGone?.(r)} />
                            </Show>
                        </li>
                    );
                }}
            </For>
        </ul>
    );
}
