/**
 * The groups the viewer is in (`/me/groups`), each saying whether they may
 * post there. Forms' group pickers and group pages' post boxes share one
 * cached copy, refreshed when the viewer joins or leaves a group.
 */
import { useQuery, type QueryClient } from '@tanstack/react-query';
import { getPath, type Schema } from './client';

export const MY_GROUPS = '/me/groups';

/** The query key of an `options` endpoint's choices. */
export const choicesKey = (endpoint: string) => ['una-rs', 'choices', endpoint];

export function useMyGroups(enabled: boolean): Schema<'Group'>[] {
    const { data } = useQuery({
        queryKey: choicesKey(MY_GROUPS),
        queryFn: ({ signal }) => getPath<Schema<'Group'>[]>('/api/v1' + MY_GROUPS, signal),
        enabled,
        staleTime: 5 * 60_000,
    });
    return Array.isArray(data) ? data : [];
}

export function refreshMyGroups(qc: QueryClient) {
    return qc.invalidateQueries({ queryKey: choicesKey(MY_GROUPS) });
}
