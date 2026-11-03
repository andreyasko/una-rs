/**
 * Keeps the app in step with una-rs's push hints while someone is signed in:
 * the header's notification count, and home feeds when followed accounts post.
 */
import { useEffect } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useCurrentUser } from 'app/context/user';
import { refreshLists } from 'app/lib/una-rs/actions';
import { subscribeRealtime } from 'app/lib/una-rs/realtime';

export default function RsRealtime() {
    const qc = useQueryClient();
    const { currentUser, setCurrentUser } = useCurrentUser();
    const signedIn = !!currentUser;
    useEffect(() => {
        if (!signedIn) return;
        return subscribeRealtime(({ type, data }) => {
            if ((type === 'notification' || type === 'notifications_read') && typeof data?.unread === 'number') {
                setCurrentUser({ notifications: data.unread, notificationsTs: Date.now() });
                if (type === 'notification') void refreshLists(qc, (endpoint) => endpoint.startsWith('/api/v1/notifications'));
            }
            if (type === 'feed.new') {
                void refreshLists(qc, (endpoint) => /\/feeds\/(home|for-you)/.test(endpoint));
            }
        });
    }, [signedIn, qc, setCurrentUser]);
    return null;
}
