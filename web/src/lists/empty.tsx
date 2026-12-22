/**
 * What a list shows when it has nothing. Its filters changed from its view's (lists/views.tsx), it says nothing
 * matches them, how many of the view's own they hide, and offers to reset them, so an empty list never reads as an
 * empty section. Otherwise it is "Nothing here yet". Either way it keeps a height of its own, so it sits in the
 * column with room around it rather than as a strip; in a side column or a shelf of cards it is the line alone.
 */
import { createEffect, createSignal, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get } from '../app/api';
import { t } from '../app/i18n';
import type { BlockProps } from '../blocks/parts';
import { FilterIcon, hasViews, useViews, XIcon, type ViewsBlock } from './views';

/** As many as one page may hold: more than this hidden reads "100+". */
const CAP = 100;

export function ListEmpty(props: BlockProps): JSX.Element {
    const block = () => props.block as unknown as ViewsBlock;
    const views = useViews(block, () => props.basePath ?? '', { search: () => props.search ?? '' });
    const roomy = () => !props.block.compact && props.block.design?.view !== 'row';
    const filtered = () => roomy() && hasViews(block()) && views.changed().length > 0;
    /** What the list holds, by its kind: `discussions`, `posts`, `photos`, `videos`, `files`, `albums` (the kinds with views). */
    const noun = () => block().kind.split('.')[0];
    const nothing = () => (
        <p class="block-empty muted" data-ui="block-empty">
            {t('web.block.empty')}
        </p>
    );
    /** How many the view's own list holds that these filters hide: up to `CAP`, and whether there are more. */
    const [hidden, setHidden] = createSignal<{ count: number; more: boolean } | null>(null);
    let asked = 0;
    createEffect(
        () => (filtered() ? ownList(block().endpoint, views.here().params) : null),
        (url) => {
            const mine = ++asked;
            setHidden(null);
            if (!url) return;
            get<{ items: unknown[]; next_cursor?: string | null }>(url).then(
                (page) => mine === asked && setHidden({ count: page.items.length, more: !!page.next_cursor }),
                () => undefined,
            );
        },
    );
    return (
        <Show
            when={filtered()}
            fallback={
                <Show when={roomy()} fallback={nothing()}>
                    <div class="list-empty" data-ui="list-empty">
                        {nothing()}
                    </div>
                </Show>
            }
        >
            <div class="list-empty" data-ui="list-empty" data-filtered="">
                <span class="list-empty-art" aria-hidden="true">
                    <FilterIcon />
                </span>
                <p class="list-empty-title">{t(`web.lists.empty.filtered.${noun()}`)}</p>
                <div class="list-empty-report" data-ui="list-empty-report">
                    <span class="list-empty-hidden" data-ui="list-empty-hidden" data-count={hidden()?.count}>
                        <Show when={hidden()?.count}>
                            <strong>
                                {hidden()!.more
                                    ? t(`web.lists.hidden.over.${noun()}`, { count: CAP })
                                    : t(`web.lists.hidden.count.${noun()}`, { count: hidden()!.count })}
                            </strong>{' '}
                            <span class="muted">{t('web.lists.hidden')}</span>
                        </Show>
                    </span>
                    <button type="button" class="button ghost small" data-ui="list-empty-reset" onClick={() => views.reset()}>
                        <span>{t('web.lists.reset_filters')}</span>
                        <XIcon />
                    </button>
                </div>
            </div>
        </Show>
    );
}

/** The list's endpoint as the view's own: what it sets in place of the filters, the rest of the query as it is. */
function ownList(endpoint: string | null | undefined, own: Record<string, string>): string | null {
    if (!endpoint?.startsWith('/api/v1/')) return null;
    const url = new URL(endpoint.slice('/api/v1'.length), 'http://local');
    for (const [name, value] of Object.entries(own)) {
        if (value) url.searchParams.set(name, value);
        else url.searchParams.delete(name);
    }
    url.searchParams.delete('cursor');
    url.searchParams.set('limit', String(CAP));
    return `${url.pathname}${url.search}`;
}
