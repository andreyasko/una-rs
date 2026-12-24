/**
 * A group's picture on its card: its cover, in the shape it was uploaded in (`Group.cover_size`; blocks.css,
 * `.own-shape`), and its face, its own picture or its name's first letter, where it has no cover and in a phone's rows. A cover whose size isn't known has no picture
 * to show: it is being processed, or couldn't be read.
 * The twin of the media in crates/una-web/templates/blocks/profiles.html.
 */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { initial } from './parts';

export type GroupPicture = { display_name: string; avatar?: string | null; cover?: string | null; cover_size?: { width: number; height: number } | null };

export function GroupCover(props: { group: GroupPicture; href: string }): JSX.Element {
    const g = () => props.group;
    return (
        <a class="profile-card-media own-shape u-media-well" href={props.href} tabindex="-1" aria-hidden="true">
            <Show when={g().cover_size}>
                {(size) => <img class="profile-card-cover" src={`${g().cover}?size=medium`} width={size().width} height={size().height} alt="" loading="lazy" />}
            </Show>
            <Show when={g().avatar} fallback={<span class="profile-card-monogram">{initial(g().display_name)}</span>}>
                {(src) => <img class="profile-card-face" src={`${src()}?size=medium`} alt="" loading="lazy" />}
            </Show>
        </a>
    );
}
