/** The `feed` block, the twin of crates/una-web/templates/blocks/feed.html: a page of a feed, each activity as its card. */
import { For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { ForMember, MemberFeed } from '../social/mount';
import { ActivityCard, Frame, type BlockProps } from './parts';

export function Feed(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['Page_Activity'];
    return (
        <Frame block={props.block} renderer="feed">
            {/* A member's feed has the composer on top and their cards (src/social/feed.tsx). */}
            <ForMember member={() => <MemberFeed block={props.block} />}>
                <ol class="feed">
                    <For each={d().items}>
                        {(a) => (
                            <li>
                                <ActivityCard a={a} />
                            </li>
                        )}
                    </For>
                </ol>
            </ForMember>
        </Frame>
    );
}
