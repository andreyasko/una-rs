/**
 * A list's own views bar, for a page whose header doesn't show it (a page without a section): Filter and Display at
 * the end of a row of their own, and what changed under it. A list that doesn't show as views draws `fallback`.
 */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { BlockProps } from '../blocks/parts';
import { hasViews, useViews, ViewChanges, ViewTools } from './views';

export function ListBar(props: BlockProps & { fallback: JSX.Element }): JSX.Element {
    const views = useViews(
        () => props.block,
        () => props.basePath ?? '',
        { search: () => props.search ?? '' },
    );
    return (
        <Show when={hasViews(props.block)} fallback={props.fallback}>
            <div class="list-views-bar" data-ui="list-views-bar">
                <ViewTools views={views} />
            </div>
            <ViewChanges views={views} />
        </Show>
    );
}
