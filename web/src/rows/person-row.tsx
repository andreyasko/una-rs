/**
 * Shared profile row primitive used across People, Group members, Reactors,
 * Message details, Profile management, and Member home account profiles.
 * Supports Option 1 online dot (only when `showOnline` is not false and the
 * profile is online; omitted on own-account chrome).
 */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import './rows.css';

export type PersonRowProfile = {
    id: string;
    display_name: string;
    handle?: string | null;
    avatar?: string | null;
    online?: boolean;
};

/** Safe Unicode-aware uppercase initial character for avatar/monogram fallbacks. */
export const initial = (name: string | null | undefined): string => {
    const trimmed = (name ?? '').trim();
    const first = [...trimmed][0];
    return first ? first.toUpperCase() : '?';
};

export function PersonRow(props: {
    profile: PersonRowProfile;
    href?: string;
    onNavigate?: () => void;
    label?: string;
    avatarSize?: 'xs' | 'sm' | 'md';
    showOnline?: boolean;
    sidebar?: boolean;
    subtitle?: JSX.Element;
    trailing?: JSX.Element;
    below?: JSX.Element;
    class?: string;
    linkClass?: string;
    ui?: string;
    attrs?: {
        id?: string;
        role?: string;
        profile?: string;
        kind?: string;
        acting?: string;
        vtRow?: boolean;
    };
    ref?: (el: HTMLLIElement) => void;
}): JSX.Element {
    const size = () => props.avatarSize ?? 'sm';
    const isOnline = () => props.showOnline !== false && Boolean(props.profile.online);
    const nameText = () => props.label ?? props.profile.display_name;

    return (
        <li
            class={props.class ? `person-row ${props.class}` : 'person-row'}
            data-ui={props.ui}
            data-sidebar={props.sidebar ? '' : undefined}
            data-id={props.attrs?.id}
            data-role={props.attrs?.role}
            data-profile={props.attrs?.profile}
            data-kind={props.attrs?.kind}
            data-acting={props.attrs?.acting}
            data-vt-row={props.attrs?.vtRow ? '' : undefined}
            ref={props.ref}
        >
            <div class="person-row-main">
                <span class="avatar-wrap" aria-hidden="true">
                    <span class={`person-row-avatar ${size()}`}>
                        <Show when={props.profile.avatar} fallback={initial(props.profile.display_name)}>
                            <img src={`${props.profile.avatar}?size=thumb`} alt="" loading="lazy" />
                        </Show>
                    </span>
                    <Show when={isOnline()}>
                        <span class={size() === 'md' ? 'online-dot md' : 'online-dot'} />
                    </Show>
                </span>
                <span class="person-row-words">
                    <Show
                        when={props.href}
                        fallback={<span class="person-name">{nameText()}</span>}
                    >
                        {(href) => (
                            <a
                                class={props.linkClass ? `person-name ${props.linkClass}` : 'person-name'}
                                href={href()}
                                onClick={props.onNavigate}
                            >
                                <bdi>{nameText()}</bdi>
                            </a>
                        )}
                    </Show>
                    <Show when={props.subtitle}>
                        {(sub) => <span class="person-row-sub">{sub()}</span>}
                    </Show>
                </span>
                <Show when={props.trailing}>
                    {(tr) => <span class="person-row-end">{tr()}</span>}
                </Show>
            </div>
            <Show when={props.below}>{props.below}</Show>
        </li>
    );
}
