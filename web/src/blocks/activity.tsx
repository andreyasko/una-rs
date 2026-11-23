/** The `activity` block, the twin of crates/una-web/templates/blocks/activity.html: one activity, as a feed shows it. */
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { ForMember, MemberActivity } from '../social/mount';
import { ActivityCard, Frame, type BlockProps } from './parts';

export function Activity(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['Activity'];
    return (
        <Frame block={props.block} renderer="activity">
            {/* A member's card has what they may do under it (src/social/item.tsx). */}
            <ForMember member={() => <MemberActivity a={d()} standalone />}>
                <ActivityCard a={d()} />
            </ForMember>
        </Frame>
    );
}
