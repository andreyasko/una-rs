/** The `attendees` block, the twin of crates/una-web/templates/blocks/attendees.html: who is going to an event, or may go. */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { t } from '../app/i18n';
import { useMore } from '../lists/controls';
import { Frame, initial, profileHref, type BlockProps } from './parts';

type Row = Schemas['EventAttendee'] & { id: string };

export function Attendees(props: BlockProps): JSX.Element {
    const { items, count, More } = useMore<Row>(props, (row) => ({ ...row, id: row.profile.id }));
    return (
        <Frame block={props.block} renderer="attendees" count={count()}>
            <ul class="sidebar-rows">
                <For each={items()}>
                    {({ profile, status }) => (
                        <li data-id={profile.id}>
                            <a class="sidebar-row" href={profileHref(profile)}>
                                <span class="avatar-wrap">
                                    <Show
                                        when={profile.avatar}
                                        fallback={
                                            <span class="avatar-monogram sm" aria-hidden="true">
                                                {initial(profile.display_name)}
                                            </span>
                                        }
                                    >
                                        {(src) => <img class="avatar sm" src={`${src()}?size=thumb`} alt="" width="36" height="36" />}
                                    </Show>
                                </span>
                                <span class="sidebar-row-body">
                                    <span class="sidebar-row-title">{profile.display_name}</span>
                                    <Show when={status === 'maybe'}>
                                        <span class="sidebar-row-sub">{t('web.event.maybe')}</span>
                                    </Show>
                                </span>
                            </a>
                        </li>
                    )}
                </For>
            </ul>
            <More />
        </Frame>
    );
}
