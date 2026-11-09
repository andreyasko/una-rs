import type { ComponentType } from 'react';
import { useTranslation } from 'react-i18next';
import { Text } from 'app/design/typography';
import { View } from 'app/design/view';
import UniList from 'app/ui/atoms/unilist';
import { BlockTitle } from 'app/ui/molecules/page/page-block';
import type { Page } from 'app/lib/una-rs/client';
import { useRsList } from 'app/lib/una-rs/use-list';
import { usePageChrome } from 'app/ui/molecules/page/page-chrome';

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
    // On a page that runs to the screen's edge on phones (a feed), the title keeps 16px in there.
    const { inset } = usePageChrome();
    const edgeOnPhones = Array.isArray(inset) && !inset.includes('mobile');
    return (
        <View className="w-full @container/list gap-2">
            {!!title && (
                <View className={edgeOnPhones ? 'px-4 sm:px-0' : ''}>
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
