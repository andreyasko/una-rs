/**
 * A list's orders, as chips under it (docs/list-navigation.md in una-rs), for blocks whose address
 * sets `sort` (`ResolvedBlock.address`). They start from the tab's own order and keep the category.
 */
import { useTranslation } from 'react-i18next';
import { NeoButton } from 'app/design/controls';
import { Row } from 'app/design/view';
import type { TypedBlock } from 'app/lib/una-rs/client';
import { useListAddress } from 'app/lib/una-rs/list-address';

const ORDERS: Record<string, [string, string][]> = {
    'discussions.list': [['activity', 'Latest activity'], ['recent', 'Newest'], ['top', 'Top'], ['popular', 'Most viewed']],
    'posts.list': [['recent', 'Newest'], ['top', 'Top'], ['popular', 'Most viewed'], ['updated', 'Recently updated']],
    'photos.list': [['recent', 'Newest'], ['top', 'Top'], ['popular', 'Most viewed']],
    'videos.list': [['recent', 'Newest'], ['top', 'Top'], ['popular', 'Most viewed']],
    'albums.list': [['recent', 'Newest'], ['updated', 'Recently updated'], ['top', 'Top'], ['popular', 'Most viewed']],
    'files.list': [['recent', 'Newest'], ['updated', 'Recently updated'], ['top', 'Top'], ['popular', 'Most viewed']],
};

/** A value of the list's endpoint (`/api/v1/posts?sort=top`): the order the tab shows now. */
function endpointValue(endpoint: string | null | undefined, name: string): string | null {
    const query = endpoint?.split('?')[1];
    return query ? new URLSearchParams(query).get(name) : null;
}

export function OrderChips({ block }: { block: TypedBlock }) {
    const { t } = useTranslation();
    const address = useListAddress();
    const orders = ORDERS[block.kind];
    if (!orders || !block.address?.includes('sort')) return null;
    const current = endpointValue(block.endpoint, 'sort') ?? orders[0]?.[0];
    const href = (sort: string) => {
        const search = new URLSearchParams(address.search);
        search.delete('cursor');
        search.set('sort', sort);
        return `${address.path}?${search}`;
    };
    return (
        <Row className="gap-1.5 flex-wrap px-4 sm:px-0" accessibilityRole="tablist" aria-label={t('Order')}>
            {orders.map(([sort, label]) => (
                <NeoButton
                    key={sort}
                    style="bordered"
                    controlSize="mini"
                    selected={sort === current}
                    label={t(label)}
                    accessibilityState={{ selected: sort === current }}
                    onPress={() => sort !== current && address.go(href(sort))}
                />
            ))}
        </Row>
    );
}
