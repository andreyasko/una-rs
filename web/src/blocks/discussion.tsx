/** The `discussion` block, the twin of crates/una-web/templates/blocks/discussion.html: one discussion with its state, its body and its poll. */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { t } from '../app/i18n';
import { Byline, Frame, Poll, type BlockProps } from './parts';

export function Discussion(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['Discussion'];
    const marks = () => (['pinned', 'locked', 'resolved'] as const).filter((mark) => d()[mark]);
    return (
        <Frame block={props.block} renderer="discussion">
            <article class="item discussion" data-id={d().id}>
                <Show when={marks().length}>
                    <p class="discussion-badges">
                        <For each={marks()}>{(mark) => <span class="chip accent">{t(`web.discussions.${mark}`)}</span>}</For>
                    </p>
                </Show>
                <h1>{d().title}</h1>
                <Byline p={d().author} at={d().created_at} />
                <Show when={d().body_html}>
                    <div class="body prose" innerHTML={d().body_html ?? ''} />
                </Show>
                <Poll poll={d().poll} />
            </article>
        </Frame>
    );
}
