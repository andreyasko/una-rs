import type { ComponentType } from 'react';
import { useTranslation } from 'react-i18next';
import { Text } from 'app/design/typography';
import { View } from 'app/design/view';
import ShowcaseRow from 'app/ui/molecules/content/showcase-row';
import { BlockWrapper } from 'app/components/block-wrapper';
import UniList from 'app/ui/atoms/unilist';
import { BlockTitle } from 'app/ui/molecules/page/page-block';
import type { Page } from 'app/lib/una-rs/client';
import { useRsList } from 'app/lib/una-rs/use-list';
import { usePageChrome } from 'app/ui/molecules/page/page-chrome';

/**
 * Side padding for a list's title on the screens where the page has none. The page says which
 * screens it pads (PageChromeProvider `inset`); layouts that don't say (the tabbed conductor, a
 * profile …) run to the edge on phones, as their blocks' square corners there assume.
 */
function edgePadding(inset: unknown): string {
    if (inset === false) return 'px-4';
    if (!Array.isArray(inset)) return 'px-4 sm:px-0';
    return [
        inset.includes('mobile') ? '' : 'px-4',
        inset.includes('tablet') ? 'sm:px-0' : 'sm:px-4',
        inset.includes('desktop') ? 'lg:px-0' : 'lg:px-4',
    ].join(' ');
}

/** Rows drawn with the page, before the list measures anything. */
const FIRST_ROWS = 20;

/**
 * A paged block: its first page comes with the page, the rest by cursor as
 * the viewer scrolls. `layout` is the item width class (see `layoutForList`);
 * `w-full` makes a single column.
 */
export function RsListBlock<T extends { id: string }>({ endpoint, first, title, layout, Card, empty }: {
    endpoint: string;
    first: Page<T> | null | undefined;
    title?: string;
    layout: string;
    Card: ComponentType<{ item: T; index?: number }>;
    empty?: string;
}) {
    const { t } = useTranslation();
    const list = useRsList<T>(endpoint, first);
    const single = layout.trim() === 'w-full';
    // Where the page runs to the screen's edge (a feed on phones), the title keeps 16px in there.
    const { inset } = usePageChrome();
    const titlePadding = edgePadding(inset);
    return (
        <View className="w-full @container/list gap-2">
            {!!title && (
                <View className={titlePadding}>
                    <BlockTitle isBg={false} isPad={false} rounded={false}>
                        {t(title)}
                    </BlockTitle>
                </View>
            )}
            {list.items.length === 0 && !list.loading ? (
                <Text className="py-6 text-center text-sm text-muted-foreground">{t(empty ?? 'Nothing here yet.')}</Text>
            ) : (
                <UniList
                    data={list.items}
                    layout={layout}
                    mode={single ? 'simple' : ''}
                    // The page's scroll view already leaves room for the page header.
                    skipHeaderOffset
                    renderItem={({ item, index }: { item: T; index: number }) => <Card item={item} index={index} />}
                    // react-virtuoso draws nothing on the server unless told how many
                    // rows to start with: the first page renders with the page.
                    initialItemCount={Math.min(list.items.length, FIRST_ROWS)}
                    onEndReached={list.loadMore}
                    onRefresh={list.refresh}
                    refreshing={list.refreshing}
                    ListFooterComponent={list.loadingMore ? <Text className="py-4 text-center text-xs text-muted-foreground">{t('Loading…')}</Text> : null}
                />
            )}
        </View>
    );
}

/**
 * A showcase: the first page in one row, in a titled block whose header links
 * to `moreUrl`, as NEO draws UNA's `browse_simple` blocks with `view: row`
 * (elements/browse-simple.tsx). Nothing when there are no items, as UNA
 * leaves out an empty showcase.
 */
export function RsShowcaseRow<T extends { id: string }>({ id, title, first, layout, Card, moreUrl }: {
    id: string;
    title?: string;
    first: Page<T> | null | undefined;
    layout: string;
    Card: ComponentType<{ item: T; index?: number }>;
    moreUrl?: string;
}) {
    const { t } = useTranslation();
    const items = first?.items ?? [];
    if (!items.length) return null;
    return (
        <BlockWrapper block={{ id, title: title ? t(title) : '', designbox_id: 11 }} config={moreUrl ? { header_more_url: moreUrl } : {}}>
            <ShowcaseRow layout={layout}>
                {items.map((item, index) => (
                    <Card key={item.id} item={item} index={index} />
                ))}
            </ShowcaseRow>
        </BlockWrapper>
    );
}
