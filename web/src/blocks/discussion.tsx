/** The `discussion` block, the twin of crates/una-web/templates/blocks/discussion.html: one discussion with its body. */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { ForMember, MemberItemBar } from '../social/mount';
import { Byline, Frame, type BlockProps } from './parts';

export function Discussion(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['Discussion'];
    return (
        <Frame block={props.block} renderer="discussion">
            <article class="item discussion" data-id={d().id}>
                <h1>{d().title}</h1>
                <Byline p={d().author} at={d().created_at} />
                <Show when={d().body_html}>
                    <div class="body" innerHTML={d().body_html ?? ''} />
                </Show>
                {/* What a member may do with it, votes among it (src/social/item.tsx); guests' markup has nothing here. */}
                <ForMember member={() => <Show when={d().viewer}>{(v) => <MemberItemBar id={d().id} kind="discussion" viewer={v()} author={d().author?.id} votes />}</Show>} />
            </article>
        </Frame>
    );
}
