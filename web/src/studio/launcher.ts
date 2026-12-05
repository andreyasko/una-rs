/**
 * Shared reactive state for Studio's OS shell: launcher order/featured/bookmarks,
 * operational notices, recent apps per operator, and live launcher search query.
 * Instantiated once inside `Studio` so the Top Bar (Dock + Notices + Search) and
 * Launcher Home stay in sync without duplicate network calls.
 */
import { createSignal } from 'solid-js';
import { get, type Schemas } from '../app/api';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { send } from '../app/send';
import { me } from '../app/session';
import { recall, remember } from '../app/storage';
import { may, opens } from './access';
import { AREAS, areaByApp, type Area, type NoticeKey } from './areas';
import { load, type Loaded } from './load';

export type Launcher = Schemas['Launcher'];
export type Notices = Schemas['Notices'];

const MAX_RECENT = 8;
const MAX_DOCK = 8;

function recentKey(): string {
    return `una.studio.recent.${me()?.account.id ?? 'anon'}`;
}

function readRecent(): string[] {
    try {
        const raw = recall(recentKey());
        if (!raw) return [];
        const parsed = JSON.parse(raw);
        return Array.isArray(parsed) ? parsed.filter((x): x is string => typeof x === 'string').slice(0, MAX_RECENT) : [];
    } catch {
        return [];
    }
}

export type StudioShell = {
    launcher: Loaded<Launcher> | null;
    notices: Loaded<Notices> | null;
    query: () => string;
    setQuery: (q: string) => void;
    recent: () => string[];
    recordVisit: (app: string) => void;
    busy: () => string | null;
    error: () => unknown;
    bookmarks: () => string[];
    featured: () => string[];
    orderedApps: () => Area[];
    dockPinned: () => Area[];
    dockRecent: (currentApp?: string) => Area[];
    noticeCount: (key?: NoticeKey) => number;
    toggleBookmark: (area: Area) => Promise<void>;
    toggleFeatured: (area: Area) => Promise<void>;
    saveOrder: (apps: string[]) => Promise<void>;
};

export function createStudioShell(): StudioShell {
    const launcher = may(me(), 'getLauncher') ? load(() => get<Launcher>('/admin/studio/launcher')) : null;
    const notices = may(me(), 'getStudioNotices') ? load(() => get<Notices>('/admin/studio/notices')) : null;
    const [query, setQuery] = createSignal('');
    const [recent, setRecent] = createSignal<string[]>(readRecent());
    const [busy, setBusy] = createSignal<string | null>(null);
    const [error, setError] = createSignal<unknown>(null);

    const recordVisit = (app: string) => {
        if (!app || app === 'dashboard') return;
        const cur = recent();
        // Keep an already-visible recent app in its slot so clicking across the Dock glides the indicator cleanly.
        if (cur.includes(app)) return;
        const next = [app, ...cur].slice(0, MAX_RECENT);
        setRecent(next);
        remember(recentKey(), JSON.stringify(next));
    };

    const bookmarks = () => launcher?.data()?.bookmarks ?? [];
    const featured = () => launcher?.data()?.featured ?? [];

    const rank = (a: Area) => {
        const at = (launcher?.data()?.order ?? []).indexOf(a.app);
        return at < 0 ? Number.MAX_SAFE_INTEGER : at;
    };

    /** All built-in apps this operator may open (excluding the Launcher root `home`), in site order. */
    const orderedApps = () =>
        AREAS.filter((a) => a.slug !== 'home' && opens(a))
            .map((a, i) => ({ a, i }))
            .sort((x, y) => rank(x.a) - rank(y.a) || x.i - y.i)
            .map(({ a }) => a);

    const dockPinned = () => {
        const all = orderedApps();
        const feat = featured();
        const pins = bookmarks();
        return [...all.filter((a) => feat.includes(a.app)), ...all.filter((a) => !feat.includes(a.app) && pins.includes(a.app))].slice(0, MAX_DOCK);
    };

    const dockRecent = (currentApp?: string) => {
        const pinnedIds = new Set(dockPinned().map((a) => a.app));
        const room = Math.max(0, MAX_DOCK - pinnedIds.size);
        if (room === 0) return [];
        const ids = [...recent()];
        if (currentApp && currentApp !== 'dashboard' && !pinnedIds.has(currentApp) && !ids.includes(currentApp)) ids.unshift(currentApp);
        const list: Area[] = [];
        for (const id of ids) {
            if (pinnedIds.has(id)) continue;
            const area = areaByApp(id);
            if (area && area.slug !== 'home' && opens(area)) list.push(area);
            if (list.length >= room) break;
        }
        return list;
    };

    const noticeCount = (key?: NoticeKey) => {
        const n = notices?.data();
        if (!n) return 0;
        if (key) return n[key] ?? 0;
        return n.moderation + n.invite_requests + n.failed_jobs;
    };

    const toggleBookmark = async (area: Area) => {
        if (busy()) return;
        const on = !bookmarks().includes(area.app);
        setBusy(`pin:${area.app}`);
        setError(null);
        try {
            await send(on ? 'PUT' : 'DELETE', `/admin/studio/bookmarks/${encodeURIComponent(area.app)}`);
            await launcher?.reload();
            notify({ title: t(on ? 'web.studio.home.pinned_note' : 'web.studio.home.unpinned_note', { area: t(`web.studio.area.${area.slug}`) }), kind: 'success' });
        } catch (e) {
            setError(e);
            notify({ title: problemText(e), kind: 'error' });
        } finally {
            setBusy(null);
        }
    };

    const toggleFeatured = async (area: Area) => {
        if (busy()) return;
        const on = !featured().includes(area.app);
        setBusy(`feature:${area.app}`);
        setError(null);
        try {
            await send(on ? 'PUT' : 'DELETE', `/admin/studio/featured/${encodeURIComponent(area.app)}`);
            await launcher?.reload();
            notify({ title: t(on ? 'web.studio.home.featured_note' : 'web.studio.home.unfeatured_note', { area: t(`web.studio.area.${area.slug}`) }), kind: 'success' });
        } catch (e) {
            setError(e);
            notify({ title: problemText(e), kind: 'error' });
        } finally {
            setBusy(null);
        }
    };

    const saveOrder = async (apps: string[]) => {
        if (busy()) return;
        setBusy('order');
        setError(null);
        try {
            await send('PUT', '/admin/studio/launcher', { apps });
            await launcher?.reload();
            notify({ title: t('web.studio.home.reordered'), kind: 'success' });
        } catch (e) {
            setError(e);
            const msg = problemText(e);
            if (msg) notify({ title: msg, kind: 'error' });
        } finally {
            setBusy(null);
        }
    };

    return {
        launcher,
        notices,
        query,
        setQuery,
        recent,
        recordVisit,
        busy,
        error,
        bookmarks,
        featured,
        orderedApps,
        dockPinned,
        dockRecent,
        noticeCount,
        toggleBookmark,
        toggleFeatured,
        saveOrder,
    };
}
