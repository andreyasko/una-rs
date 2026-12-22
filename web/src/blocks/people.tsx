import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { Frame, initial, profileHref, type BlockProps } from './parts';

type Person = { profile: { id: string; kind?: string; display_name: string; avatar?: string | null }; replies: number };

/** Who replied in a discussion, those who replied most first; nothing while nobody has. */
export function People(props: BlockProps): JSX.Element {
    const people = () => props.block.data as Person[];
    return (
        <Show when={people().length}>
            <Frame block={props.block} renderer="people">
                <ul class="sidebar-rows">
                    <For each={people()}>
                        {({ profile, replies }) => (
                            <li>
                                <a class="sidebar-row" href={profileHref({ id: profile.id, kind: profile.kind ?? 'person' })}>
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
                                        <span class="sidebar-row-sub">
                                            {t('web.discussions.replies_label')}: {replies}
                                        </span>
                                    </span>
                                </a>
                            </li>
                        )}
                    </For>
                </ul>
            </Frame>
        </Show>
    );
}
