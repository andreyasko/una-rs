/**
 * Keeps the app in step with una-rs while someone is signed in, through the
 * change stream (`lib/una-rs/live.ts`): cached feeds, counts and
 * notifications update in place, new home entries arrive on top, and the
 * header's notification count follows. For You has no stream yet and
 * refetches on `feed.new`.
 */
import { useEffect } from 'react';
import { AppState, Platform } from 'react-native';
import { useQueryClient } from '@tanstack/react-query';
import { useCurrentUser } from 'app/context/user';
import { refreshLists } from 'app/lib/una-rs/actions';
import { applySync, cachesChanged, hello, isListQuery, resetLive, syncNow, type SyncFrame } from 'app/lib/una-rs/live';
import { subscribeRealtime } from 'app/lib/una-rs/realtime';

export default function RsRealtime() {
    const qc = useQueryClient();
    const { currentUser, setCurrentUser } = useCurrentUser();
    const signedIn = !!currentUser;
    useEffect(() => {
        if (!signedIn) return;
        const setUnread = (unread: number) => setCurrentUser({ notifications: unread, notificationsTs: Date.now() });
        const stop = subscribeRealtime(({ type, data }) => {
            if (type === 'open') hello(qc);
            else if (type === 'sync' && data) {
                applySync(qc, data as SyncFrame, (badges) => {
                    if (typeof badges.notifications === 'number') setUnread(badges.notifications);
                });
            } else if ((type === 'notification' || type === 'notifications_read') && typeof data?.unread === 'number') {
                setUnread(data.unread);
            } else if (type === 'feed.new') {
                void refreshLists(qc, (endpoint) => /\/feeds\/for-you/.test(endpoint));
            }
        });
        const unwatch = qc.getQueryCache().subscribe((event) => {
            if ((event.type === 'updated' || event.type === 'removed') && isListQuery(event.query)) cachesChanged(qc);
        });
        // Coming back to the app: catch up at once rather than on the next change.
        const onVisible = () => {
            if (typeof document !== 'undefined' && document.visibilityState === 'visible') syncNow();
        };
        const appState = Platform.OS === 'web' ? null : AppState.addEventListener('change', (s) => s === 'active' && syncNow());
        if (Platform.OS === 'web' && typeof document !== 'undefined') document.addEventListener('visibilitychange', onVisible);
        return () => {
            stop();
            unwatch();
            appState?.remove();
            if (Platform.OS === 'web' && typeof document !== 'undefined') document.removeEventListener('visibilitychange', onVisible);
            resetLive();
        };
    }, [signedIn, qc, setCurrentUser]);
    return null;
}
