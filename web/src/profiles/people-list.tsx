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
import { profilePath } from '../app/embedded';
import { RowActions } from '../rows/actions';
import { initial, PersonRow as UnifiedPersonRow } from '../rows/person-row';
import type { RowAction } from '../rows/logic';
import type { Profile } from './api';

export type PersonRow = { profile: Profile; note?: string | null; actions?: RowAction[] };

export function PeopleList<R>(props: { rows: R[]; view: (row: R) => PersonRow; label?: string; compact?: boolean; shelf?: boolean; busy?: boolean; onGone?: (row: R) => void }): JSX.Element {
    return (
        <Show
            when={!props.compact}
            fallback={
                <ul class="sidebar-rows" data-ui="people-list" aria-label={props.label} aria-busy={props.busy ? 'true' : undefined}>
                    <For each={props.rows}>
                        {(r) => {
                            const row = props.view(r);
                            return (
                                <UnifiedPersonRow
                                    sidebar
                                    class="person"
                                    ui="person"
                                    attrs={{ id: row.profile.id, vtRow: true }}
                                    profile={row.profile}
                                    avatarSize="sm"
                                    href={profilePath(row.profile)}
                                    subtitle={
                                        row.profile.handle || row.note ? (
                                            <>
                                                <Show when={row.profile.handle}>
                                                    <span class="handle">@{row.profile.handle}</span>
                                                </Show>
                                                <Show when={row.note}>
                                                    <span class="muted person-note">{row.note}</span>
                                                </Show>
                                            </>
                                        ) : undefined
                                    }
                                    trailing={
                                        row.actions?.length ? (
                                            <RowActions id={row.profile.id} name={row.profile.display_name} actions={row.actions} layout="sidebar" onGone={() => props.onGone?.(r)} />
                                        ) : undefined
                                    }
                                />
                            );
                        }}
                    </For>
                </ul>
            }
        >
            <ul class="profile-grid people-list" data-ui="people-list" data-view={props.shelf ? 'row' : undefined} aria-label={props.label} aria-busy={props.busy ? 'true' : undefined}>
                <For each={props.rows}>
                    {(r) => {
                        const row = props.view(r);
                        const href = () => profilePath(row.profile);
                        return (
                            <li>
                                <article class="u-card profile-card person" data-ui="person" data-id={row.profile.id} data-vt-row>
                                    <a class="profile-card-media u-media-well" href={href()} tabindex="-1" aria-hidden="true">
                                        <Show
                                            when={row.profile.avatar}
                                            fallback={<span class="profile-card-monogram">{initial(row.profile.display_name)}</span>}
                                        >
                                            {(src) => <img src={`${src()}?size=medium`} alt="" loading="lazy" />}
                                        </Show>
                                        <Show when={(row.profile as { online?: boolean }).online}>
                                            <span class="online-dot md" />
                                        </Show>
                                    </a>
                                    <div class="profile-card-body">
                                        <a class="name person-name" href={href()}>
                                            <bdi>{row.profile.display_name}</bdi>
                                        </a>
                                        <span class="profile-card-sub">
                                            <Show when={row.profile.handle}>
                                                <span class="handle">@{row.profile.handle}</span>
                                            </Show>
                                            <Show when={row.profile.handle && row.note}> · </Show>
                                            <Show when={row.note}>
                                                <span class="person-note">{row.note}</span>
                                            </Show>
                                        </span>
                                    </div>
                                    <Show when={row.actions?.length}>
                                        <div class="profile-card-actions">
                                            <RowActions id={row.profile.id} name={row.profile.display_name} actions={row.actions} layout="card" onGone={() => props.onGone?.(r)} />
                                        </div>
                                    </Show>
                                </article>
                            </li>
                        );
                    }}
                </For>
            </ul>
        </Show>
    );
}
