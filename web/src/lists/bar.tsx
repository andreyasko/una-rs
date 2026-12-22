/**
 * A list's own views bar: Filter and Display at the end of a row of their own, where the page's header doesn't show
 * them (`hosted`; a page without a section). A side column's list has none, and a kind without views neither.
 */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { BlockProps } from '../blocks/parts';
import { hasViews, useViews, ViewTools } from './views';

export function ListBar(props: BlockProps): JSX.Element {
    const views = useViews(
        () => props.block,
        () => props.basePath ?? '',
        { search: () => props.search ?? '' },
    );
    return (
        <Show when={hasViews(props.block) && !props.block.hosted && !props.block.compact}>
            <div class="list-views-bar" data-ui="list-views-bar">
                <ViewTools views={views} />
            </div>
        </Show>
    );
}
