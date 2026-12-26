/**
 * The `comments` block, the twin of crates/una-web/templates/blocks/comments.html: comments on an item, oldest first,
 * as plain text, with how many replies each has. Guests read the first page of them alone, so where there is more, a
 * link says who may read it.
 */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { t } from '../app/i18n';
import { Byline, Frame, type BlockProps } from './parts';

export function Comments(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['Page_Comment'];
    const more = () => !!d().next_cursor || d().items.some((c) => c.replies > 0);
    return (
        <Frame block={props.block} renderer="comments">
            <ol class="comments">
                <For each={d().items}>
                    {(c) => (
                        <li id={`comment-${c.id}`}>
                            <Byline p={c.author} at={c.created_at} />
                            <p class={c.deleted ? 'text muted' : 'text'}>{c.deleted ? t('web.thread.deleted') : c.body}</p>
                            <Show when={c.replies > 0}>
                                <p class="muted small" data-ui="comment-replies">
                                    {t('web.discussions.replies_label')}: {c.replies}
                                </p>
                            </Show>
                        </li>
                    )}
                </For>
            </ol>
            {/* No path: a member's page, which draws this until the thread's code has come. */}
            <Show when={props.block.path && more()}>
                <p>
                    <a class="button small" data-ui="comments-sign-in" href={`/sign-in?next=${encodeURIComponent(`${props.block.path}#comments`)}`}>
                        {t('web.thread.sign_in')}
                    </a>
                </p>
            </Show>
        </Frame>
    );
}
