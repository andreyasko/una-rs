import { useInfiniteQuery } from '@tanstack/react-query';
import { appSetting } from 'app/lib/util';
import { getPath, withCursor, type Page } from './client';

/**
 * A una-rs list, page by page through its cursor. `first` is the page the
 * resolved block already carries, so the list renders without a request.
 */
export function useRsList<T>(endpoint: string, first: Page<T> | null | undefined) {
    const query = useInfiniteQuery({
        queryKey: ['una-rs', 'list', endpoint],
        queryFn: ({ pageParam, signal }) =>
            getPath<Page<T>>(typeof pageParam === 'string' ? withCursor(endpoint, pageParam) : endpoint, signal),
        getNextPageParam: (last: Page<T>) => last.next_cursor || undefined,
        initialData: first ? { pages: [first], pageParams: [undefined] } : undefined,
        staleTime: (appSetting('browse', 'stale_time') as number | undefined) ?? 30_000,
        retry: 1,
    });
    const items = query.data?.pages.flatMap((page) => page.items) ?? [];
    return {
        items,
        hasMore: !!query.hasNextPage,
        loadMore: () => {
            if (query.hasNextPage && !query.isFetchingNextPage) void query.fetchNextPage();
        },
        loading: query.isLoading,
        loadingMore: query.isFetchingNextPage,
        refresh: () => query.refetch(),
        refreshing: query.isRefetching,
        error: query.error,
    };
}
