/**
 * Keeps the app in step with una-rs while someone is signed in, through the
 * change stream (`lib/una-rs/live.ts`): cached feeds, counts and
 * notifications update in place, new home entries arrive on top, and the
 * header's notification count follows. For You has no stream yet and
 * refetches on `feed.new`. When the site's settings change (`config.changed`),
 * what they decide is asked for again (`lib/una-rs/settings-watch.ts`).
 */
import { useEffect } from 'react';
import { AppState, Platform } from 'react-native';
import type { Schema } from 'una-rs-client';
import { useQueryClient, type QueryClient } from '@tanstack/react-query';
import { useMenuDataStore } from 'app/context/menu-data';
import { useCurrentUser, useCurrentUserStore } from 'app/context/user';
import { refreshMenus } from 'app/lib/una-rs';
import { refreshLists } from 'app/lib/una-rs/actions';
import { applySync, cachesChanged, hello, isListQuery, resetLive, syncNow, type SyncFrame } from 'app/lib/una-rs/live';
import { CLOSE_PROFILE_CHANGED, CLOSE_SESSION_ENDED, subscribeRealtime } from 'app/lib/una-rs/realtime';
import { unaRsRequest } from 'app/lib/una-rs/http';
import { toUser } from 'app/lib/una-rs/page';
import { saysWhatMayBeDone, watchSettings } from 'app/lib/una-rs/settings-watch';
import { cursorChanged, flush, forgetDirty, isStoredList, listChanged } from 'app/lib/una-rs/keep';
import { connectionBack, drain } from 'app/lib/una-rs/pending';
import * as store from 'app/lib/una-rs/store';
import { onConnectionBack } from 'app/lib/una-rs/online';
import { loadMessenger, messengerIfLoaded } from 'app/lib/una-rs/messenger-loader';
import { forgetOfflinePages, keepPagesOffline } from 'app/lib/una-rs/offline-pages';

/**
 * The header's messenger count. `counters` replaces the notification count too
 * (`context/user.ts`), so the current one goes along.
 */
function setMessagesBadge(count: number) {
    const { currentUser, setCurrentUser } = useCurrentUserStore.getState();
    if (!currentUser) return;
    const counters = { ...currentUser.counters, bx_notifications: currentUser.notifications ?? 0, bx_messenger_new_messages: count };
    setCurrentUser({ counters });
}

/** The menus on screen, once una-rs has answered them all. */
async function redrawMenus() {
    if (!(await refreshMenus())) return;
    const { menus, fetchMenu } = useMenuDataStore.getState();
    // The site's own menus; one asked for with parameters is a conversation's.
    for (const key of Object.keys(menus)) if (!key.startsWith('{')) void fetchMenu(key, true);
}

/** What the viewer may do now, who they are being the same. */
async function reloadViewer() {
    const me = await unaRsRequest<Schema<'Me'>>('/api/v1/me');
    const { currentUser, setCurrentUser } = useCurrentUserStore.getState();
    const user = me.status === 200 ? toUser(me.body) : undefined;
    if (!user || !currentUser || String(user.id) !== String(currentUser.id)) return;
    // Whether an address is being confirmed is this app's to say, not una-rs's.
    setCurrentUser({ ...user, confirm_pending: currentUser.confirm_pending });
}

/** Asks again for what the site's settings decide. */
function askAgain(qc: QueryClient) {
    if (!useCurrentUserStore.getState().currentUser) return;
    void reloadViewer();
    void redrawMenus();
    // What is on screen now, the rest when it is next shown.
    void qc.invalidateQueries({ predicate: (query) => saysWhatMayBeDone(query.queryKey) });
    syncNow();
}

/** One for the app, as its socket is: a page left meanwhile doesn't lose the question. */
let heardOfSettings: ReturnType<typeof watchSettings> | null = null;

export default function RsRealtime() {
    const qc = useQueryClient();
    const { currentUser, setCurrentUser } = useCurrentUser();
    const signedIn = !!currentUser;
    const profile = currentUser ? String(currentUser.id) : currentUser;

    // The device's store follows the viewer: theirs while signed in, nothing for guests.
    useEffect(() => {
        if (profile === false) {
            forgetDirty();
            void store.wipe();
        } else if (profile) {
            void store.openFor(profile).then(() => drain());
            keepPagesOffline();
        }
    }, [profile]);

    // Pages kept for offline go with the rest of the viewer's copy.
    useEffect(() => store.onWipe(forgetOfflinePages), []);

    // Lists and the cursor are kept on the device; writes go out when the connection is back.
    useEffect(() => {
        if (!signedIn) return;
        // Lists a page brought (added with their first page) and lists that changed since.
        for (const query of qc.getQueryCache().getAll()) if (isStoredList(query)) listChanged(qc, query);
        const unwatch = qc.getQueryCache().subscribe((event) => {
            if ((event.type === 'added' || event.type === 'updated') && isStoredList(event.query)) listChanged(qc, event.query);
        });
        const unNet = onConnectionBack(connectionBack);
        const onHide = () => void flush(qc);
        const appState = Platform.OS === 'web' ? null : AppState.addEventListener('change', (s) => s !== 'active' && onHide());
        if (Platform.OS === 'web' && typeof window !== 'undefined') window.addEventListener('pagehide', onHide);
        return () => {
            unwatch();
            unNet();
            appState?.remove();
            if (Platform.OS === 'web' && typeof window !== 'undefined') window.removeEventListener('pagehide', onHide);
        };
    }, [signedIn, qc]);

    // The messenger (`lib/una-rs/messenger.ts`): whose it is, and the header's count of
    // conversations with unread messages.
    // It loads for members only; a guest clears it only if a member had loaded it.
    useEffect(() => {
        if (!signedIn) {
            void messengerIfLoaded()?.then((m) => m.messengerViewer(null));
            return;
        }
        let gone = false;
        const messenger = loadMessenger();
        void messenger.then((m) => {
            if (gone) return;
            m.messengerViewer(profile ?? null);
            m.onUnreadConversations(setMessagesBadge);
            void m.refreshUnread();
        });
        return () => {
            gone = true;
            void messenger.then((m) => m.onUnreadConversations(null));
        };
    }, [signedIn, profile, setCurrentUser]);

    useEffect(() => {
        if (!signedIn) return;
        const setUnread = (unread: number) => setCurrentUser({ notifications: unread, notificationsTs: Date.now() });
        heardOfSettings ??= watchSettings({ ask: () => askAgain(qc) });
        const stop = subscribeRealtime((message) => {
            const { type, data } = message;
            heardOfSettings?.(message);
            if (type === 'open') {
                void hello(qc);
                connectionBack();
            } else if (type === 'sync' && data) {
                applySync(qc, data as SyncFrame, (badges) => {
                    if (typeof badges.notifications === 'number') setUnread(badges.notifications);
                    if (typeof badges.messages === 'number') setMessagesBadge(badges.messages);
                });
                cursorChanged(qc);
            } else if ((type === 'notification' || type === 'notifications_read') && typeof data?.unread === 'number') {
                setUnread(data.unread);
            } else if (type.startsWith('messages.')) {
                void loadMessenger().then((m) => m.messengerRealtime(type, data));
            } else if (type === 'feed.new') {
                void refreshLists(qc, (endpoint) => /\/feeds\/for-you/.test(endpoint));
            } else if (type === 'close' && data?.code === CLOSE_PROFILE_CHANGED) {
                // The session acts as another profile: the cursor and the holds were the old one's.
                resetLive();
            } else if (type === 'close' && data?.code === CLOSE_SESSION_ENDED) {
                // The server says the session ended: ask who is signed in. Nobody: the app is a
                // guest's, which unsubscribes and ends the socket's retries. Somebody, or no
                // answer: the socket comes back by itself.
                void unaRsRequest('/api/v1/me').then((me) => {
                    if (me.status === 401) setCurrentUser(false);
                });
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
