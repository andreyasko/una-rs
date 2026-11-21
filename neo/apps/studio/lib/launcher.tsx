'use client';

import { usePathname } from 'next/navigation';
import { createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react';
import { DEFAULT_FEATURED, SYSTEM_APPS, appForPath, hasOwnApp, moduleApp, type App } from './apps';
import { api, type Schema } from './api';
import { ANY_STUDIO, STUDIO, can, useSession } from './session';
import { useLoad } from './use-load';

export type Tile = App & { badge?: string; off?: boolean };

type Launcher = {
    /** Every app the viewer may open, in the site's order. */
    tiles: Tile[];
    byId: (id: string) => Tile | undefined;
    featured: string[];
    bookmarks: string[];
    /** The last apps opened in this browser, newest first. */
    recent: string[];
    query: string;
    setQuery: (query: string) => void;
    editing: boolean;
    setEditing: (on: boolean) => void;
    /** Holders of `studio.apps` arrange the launcher and feature apps; everyone bookmarks. */
    canArrange: boolean;
    move: (id: string, to: number) => Promise<void>;
    toggleBookmark: (id: string) => Promise<void>;
    toggleFeatured: (id: string) => Promise<void>;
};

const LauncherContext = createContext<Launcher | null>(null);
const RECENT_KEY = 'studio.recent';

function badge(n: number | undefined): string | undefined {
    if (!n) return undefined;
    return n >= 100 ? '99+' : String(n);
}

function readRecent(): string[] {
    try {
        const value = JSON.parse(localStorage.getItem(RECENT_KEY) ?? '[]');
        return Array.isArray(value) ? value.filter((v): v is string => typeof v === 'string') : [];
    } catch {
        return [];
    }
}

export function LauncherProvider({ children }: { children: React.ReactNode }) {
    const { me } = useSession();
    // Any part of Studio lists the modules, for their apps.
    const studio = can(me, ANY_STUDIO);
    const arrange = can(me, STUDIO.apps);
    const pathname = usePathname();
    const [query, setQuery] = useState('');
    const [editing, setEditing] = useState(false);

    const modules = useLoad<Schema<'ModuleState'>[]>(() => (studio ? api.GET('/api/v1/admin/modules') : Promise.resolve({})), [studio]);
    const prefs = useLoad(() => api.GET('/api/v1/admin/studio/launcher'), []);
    const notices = useLoad(() => api.GET('/api/v1/admin/studio/notices'), [pathname === '/']);

    // Remember the apps opened, for the dock.
    const recent = useMemo(() => {
        const app = appForPath(pathname);
        const before = readRecent();
        return app ? [app.id, ...before.filter((id) => id !== app.id)].slice(0, 5) : before;
    }, [pathname]);
    useEffect(() => {
        try {
            localStorage.setItem(RECENT_KEY, JSON.stringify(recent));
        } catch {
            // Private windows: the dock just has no recent apps.
        }
    }, [recent]);

    const tiles = useMemo(() => {
        const n = notices.data;
        const all: Tile[] = [
            ...SYSTEM_APPS.filter((app) => app.needs === null || can(me, app.needs)).map((app) => ({
                ...app,
                badge:
                    app.id === 'moderation'
                        ? badge(n?.moderation)
                        : app.id === 'dashboard'
                            ? badge(n?.failed_jobs)
                            : app.id === 'security' && studio && !me?.account.two_factor
                                ? '!'
                                : undefined,
            })),
            ...(modules.data ?? [])
                .filter(hasOwnApp)
                .filter((m) => can(me, moduleApp(m.name).needs ?? []))
                .map((m) => ({ ...moduleApp(m.name), off: !m.enabled, badge: m.name === 'invites' ? badge(n?.invite_requests) : undefined }))
                .sort((a, b) => a.title.localeCompare(b.title)),
        ];
        const order = prefs.data?.order ?? [];
        const rank = (id: string) => (order.includes(id) ? order.indexOf(id) : order.length + all.findIndex((t) => t.id === id));
        return [...all].sort((a, b) => rank(a.id) - rank(b.id));
    }, [me, studio, modules.data, prefs.data, notices.data]);

    const byId = useCallback((id: string) => tiles.find((t) => t.id === id), [tiles]);
    const featured = prefs.data && (prefs.data.featured.length || prefs.data.order.length) ? prefs.data.featured : DEFAULT_FEATURED;
    const bookmarks = prefs.data?.bookmarks ?? [];

    const move = async (id: string, to: number) => {
        const ids = tiles.map((t) => t.id).filter((t) => t !== id);
        ids.splice(Math.max(0, Math.min(to, ids.length)), 0, id);
        prefs.setData(prefs.data && { ...prefs.data, order: ids });
        await api.PUT('/api/v1/admin/studio/launcher', { body: { apps: ids } });
    };
    const toggleBookmark = async (id: string) => {
        const on = !bookmarks.includes(id);
        const path = { params: { path: { app: id } } };
        await (on ? api.PUT('/api/v1/admin/studio/bookmarks/{app}', path) : api.DELETE('/api/v1/admin/studio/bookmarks/{app}', path));
        await prefs.reload();
    };
    const toggleFeatured = async (id: string) => {
        const on = !featured.includes(id);
        const path = { params: { path: { app: id } } };
        // The first change turns the defaults into the site's own list.
        if (!prefs.data?.featured.length && on) {
            for (const app of DEFAULT_FEATURED) await api.PUT('/api/v1/admin/studio/featured/{app}', { params: { path: { app } } });
        }
        await (on ? api.PUT('/api/v1/admin/studio/featured/{app}', path) : api.DELETE('/api/v1/admin/studio/featured/{app}', path));
        await prefs.reload();
    };

    const value: Launcher = {
        tiles,
        byId,
        featured,
        bookmarks,
        recent,
        query,
        setQuery,
        editing,
        setEditing,
        canArrange: arrange,
        move,
        toggleBookmark,
        toggleFeatured,
    };
    return <LauncherContext.Provider value={value}>{children}</LauncherContext.Provider>;
}

export function useLauncher(): Launcher {
    const value = useContext(LauncherContext);
    if (!value) throw new Error('useLauncher outside LauncherProvider');
    return value;
}

/** Tiles whose title starts with the query (any word of it), as UNA's launcher matches. */
export function matching(tiles: Tile[], query: string): Tile[] {
    const needle = query.trim().toLowerCase();
    if (!needle) return tiles;
    return tiles.filter((t) => t.title.toLowerCase().split(/\s+/).some((word) => word.startsWith(needle)) || t.title.toLowerCase().startsWith(needle));
}
