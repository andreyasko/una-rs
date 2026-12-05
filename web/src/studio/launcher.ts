/**
 * Shared reactive state for Studio's OS shell: launcher order/featured/bookmarks,
 * custom and built-in categories with Studio-role visibility, app-to-category
 * overrides, operational notices, recent apps per operator, and live launcher
 * search query. Instantiated once inside `Studio` so the Top Bar (Dock + Notices
 * + App Switcher + Search) and Launcher Home stay in sync without duplicate
 * network calls.
 */
import { createSignal } from 'solid-js';
import { get, type Schemas } from '../app/api';
import { has, t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { send } from '../app/send';
import { me } from '../app/session';
import { recall, remember } from '../app/storage';
import { may, opens } from './access';
import { AREAS, areaByApp, CATEGORIES, type Area, type CategoryKey, type NoticeKey } from './areas';
import { load, type Loaded } from './load';

export type Launcher = Schemas['Launcher'];
export type LauncherCategory = Schemas['LauncherCategory'];
export type AppCategory = Schemas['AppCategory'];
export type Notices = Schemas['Notices'];

export type ResolvedCategory = {
    key: string;
    /** Localized label (custom title when set, otherwise built-in translation or key). */
    label: string;
    /** Stored custom title, or `null` when using the built-in localized name. */
    customTitle: string | null;
    position: number;
    builtin: boolean;
    /** True when backed by a row in `studio_categories` (all custom categories and customized built-ins). */
    stored: boolean;
    /** Studio role keys allowed to see this category; empty shows it to everyone. */
    visibleToRoles: string[];
};

const MAX_RECENT = 8;
const MAX_DOCK = 8;
const BUILTIN_SET = new Set<string>(CATEGORIES);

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

export type CategoryInput = {
    key: string;
    title: string | null;
    position: number;
    visible_to_roles: string[];
};

export type CategoryPatch = {
    title?: string | null;
    position?: number;
    visible_to_roles?: string[];
};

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
    categories: () => ResolvedCategory[];
    categoryOf: (area: Area) => string;
    categoryLabel: (key: string) => string;
    orderedApps: () => Area[];
    visibleApps: () => Area[];
    dockPinned: () => Area[];
    dockRecent: (currentApp?: string) => Area[];
    noticeCount: (key?: NoticeKey) => number;
    toggleBookmark: (area: Area) => Promise<void>;
    toggleFeatured: (area: Area) => Promise<void>;
    saveOrder: (apps: string[]) => Promise<void>;
    createCategory: (input: CategoryInput) => Promise<void>;
    updateCategory: (key: string, patch: CategoryPatch) => Promise<void>;
    deleteCategory: (cat: ResolvedCategory) => Promise<void>;
    setAppCategory: (area: Area, category: string) => Promise<void>;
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
    const hiddenSet = () => new Set(launcher?.data()?.hidden_categories ?? []);

    const builtinLabel = (key: string) =>
        has(`web.studio.category.${key}`) ? t(`web.studio.category.${key}`) : key;

    const categories = (): ResolvedCategory[] => {
        const data = launcher?.data();
        const hidden = hiddenSet();
        const stored = new Map<string, LauncherCategory>();
        for (const c of data?.categories ?? []) stored.set(c.key, c);

        const list: { cat: ResolvedCategory; tie: number }[] = [];
        CATEGORIES.forEach((key: CategoryKey, i) => {
            if (hidden.has(key)) return;
            const row = stored.get(key);
            list.push({
                cat: {
                    key,
                    label: row?.title ?? builtinLabel(key),
                    customTitle: row?.title ?? null,
                    position: row ? row.position : i,
                    builtin: true,
                    stored: !!row,
                    visibleToRoles: row?.visible_to_roles ?? [],
                },
                tie: i,
            });
        });

        let customTie = CATEGORIES.length;
        for (const row of data?.categories ?? []) {
            if (BUILTIN_SET.has(row.key) || hidden.has(row.key)) continue;
            list.push({
                cat: {
                    key: row.key,
                    label: row.title ?? row.key,
                    customTitle: row.title,
                    position: row.position,
                    builtin: false,
                    stored: true,
                    visibleToRoles: row.visible_to_roles,
                },
                tie: customTie++,
            });
        }

        return list
            .sort((a, b) => a.cat.position - b.cat.position || a.tie - b.tie || a.cat.key.localeCompare(b.cat.key))
            .map((x) => x.cat);
    };

    const categoryOf = (area: Area): string => {
        const assigned = launcher?.data()?.app_categories?.find((x) => x.app === area.app)?.category;
        return assigned ?? area.category ?? '';
    };

    const categoryLabel = (key: string): string => {
        const found = categories().find((c) => c.key === key);
        if (found) return found.label;
        return builtinLabel(key);
    };

    const rank = (a: Area) => {
        const at = (launcher?.data()?.order ?? []).indexOf(a.app);
        return at < 0 ? Number.MAX_SAFE_INTEGER : at;
    };

    /** All built-in apps this operator may open (excluding Launcher root `home`), in site order. */
    const orderedApps = () =>
        AREAS.filter((a) => a.slug !== 'home' && opens(a))
            .map((a, i) => ({ a, i }))
            .sort((x, y) => rank(x.a) - rank(y.a) || x.i - y.i)
            .map(({ a }) => a);

    /** Apps whose effective category is visible to this operator's Studio roles. */
    const visibleApps = () => {
        const hidden = hiddenSet();
        if (hidden.size === 0) return orderedApps();
        return orderedApps().filter((a) => !hidden.has(categoryOf(a)));
    };

    const dockPinned = () => {
        const all = visibleApps();
        const feat = featured();
        const pins = bookmarks();
        return [...all.filter((a) => feat.includes(a.app)), ...all.filter((a) => !feat.includes(a.app) && pins.includes(a.app))].slice(0, MAX_DOCK);
    };

    const dockRecent = (currentApp?: string) => {
        const hidden = hiddenSet();
        const pinnedIds = new Set(dockPinned().map((a) => a.app));
        const room = Math.max(0, MAX_DOCK - pinnedIds.size);
        if (room === 0) return [];
        const ids = [...recent()];
        if (currentApp && currentApp !== 'dashboard' && !pinnedIds.has(currentApp) && !ids.includes(currentApp)) ids.unshift(currentApp);
        const list: Area[] = [];
        for (const id of ids) {
            if (pinnedIds.has(id)) continue;
            const area = areaByApp(id);
            if (area && area.slug !== 'home' && opens(area) && !hidden.has(categoryOf(area))) list.push(area);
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

    const createCategory = async (input: CategoryInput) => {
        await send('POST', '/admin/studio/categories', input);
        await launcher?.reload();
        const label = input.title ?? builtinLabel(input.key);
        notify({ title: t('web.studio.categories.created', { category: label }), kind: 'success' });
    };

    const updateCategory = async (key: string, patch: CategoryPatch) => {
        await send('PATCH', `/admin/studio/categories/${encodeURIComponent(key)}`, patch);
        await launcher?.reload();
        const label = patch.title ?? builtinLabel(key);
        notify({ title: t('web.studio.categories.updated', { category: label }), kind: 'success' });
    };

    const deleteCategory = async (cat: ResolvedCategory) => {
        await send('DELETE', `/admin/studio/categories/${encodeURIComponent(cat.key)}`);
        await launcher?.reload();
        notify({
            title: t(cat.builtin ? 'web.studio.categories.reset_done' : 'web.studio.categories.deleted', { category: cat.label }),
            kind: 'success',
        });
    };

    const setAppCategory = async (area: Area, category: string) => {
        if (busy()) return;
        if (categoryOf(area) === category) return;
        setBusy(`cat:${area.app}`);
        setError(null);
        try {
            // Returning an app to its built-in category clears its explicit override.
            const target = area.category && category === area.category ? null : category;
            await send('PUT', `/admin/studio/apps/${encodeURIComponent(area.app)}/category`, { category: target });
            await launcher?.reload();
            notify({
                title: t('web.studio.categories.moved_app', {
                    app: t(`web.studio.area.${area.slug}`),
                    category: categoryLabel(category),
                }),
                kind: 'success',
            });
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
        categories,
        categoryOf,
        categoryLabel,
        orderedApps,
        visibleApps,
        dockPinned,
        dockRecent,
        noticeCount,
        toggleBookmark,
        toggleFeatured,
        saveOrder,
        createCategory,
        updateCategory,
        deleteCategory,
        setAppCategory,
    };
}
