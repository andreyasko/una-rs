'use client';

import Link from 'next/link';
import { useState } from 'react';
import { AppIcon } from '@/components/app-icon';
import { GROUPS, SYSTEM_APPS, hasOwnApp, moduleApp, type App } from '@/lib/apps';
import { api, type Schema } from '@/lib/api';
import { ADMIN, MODERATE, can, useSession } from '@/lib/session';
import { useLoad } from '@/lib/use-load';

type Counted = { items: unknown[]; next_cursor?: string | null };
type Tile = App & { badge?: string; off?: boolean };

function count(...pages: (Counted | undefined)[]): string | undefined {
    const total = pages.reduce((n, p) => n + (p?.items.length ?? 0), 0);
    if (!total) return undefined;
    return pages.some((p) => p?.next_cursor) ? `${total}+` : String(total);
}

export default function Launcher() {
    const { me } = useSession();
    const admin = can(me, ADMIN);
    const moderator = can(me, MODERATE);
    const [query, setQuery] = useState('');

    const modules = useLoad<Schema<'ModuleState'>[]>(() => (admin ? api.GET('/api/v1/admin/modules') : Promise.resolve({})), [admin]);
    const reports = useLoad<Counted>(() => (moderator ? api.GET('/api/v1/moderation/reports', { params: { query: { limit: 50 } } }) : Promise.resolve({})), [moderator]);
    const pending = useLoad<Counted>(() => (moderator ? api.GET('/api/v1/moderation/pending', { params: { query: { limit: 50 } } }) : Promise.resolve({})), [moderator]);

    const tiles: Tile[] = [
        ...SYSTEM_APPS.filter((app) => app.needs === null || can(me, app.needs)).map((app) => ({
            ...app,
            badge:
                app.id === 'moderation'
                    ? count(reports.data, pending.data)
                    : app.id === 'security' && admin && !me?.account.two_factor
                        ? '!'
                        : undefined,
        })),
        ...(modules.data ?? [])
            .filter(hasOwnApp)
            .map((m) => ({ ...moduleApp(m.name), off: !m.enabled }))
            .sort((a, b) => a.title.localeCompare(b.title)),
    ];

    const needle = query.trim().toLowerCase();
    const shown = tiles.filter((t) => !needle || `${t.title} ${t.description}`.toLowerCase().includes(needle));

    return (
        <div className="space-y-8">
            <div className="flex flex-wrap items-end justify-between gap-4">
                <div>
                    <h1 className="text-3xl font-bold tracking-tight text-wall-ink">Studio</h1>
                    <p className="mt-1 text-sm text-wall-muted">Everything that runs the site, one app at a time.</p>
                </div>
                <label className="flex h-10 w-full items-center gap-2 rounded-xl border border-white/20 bg-wall-glass px-3 backdrop-blur-xl focus-within:outline-2 focus-within:outline-accent sm:w-72">
                    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true" className="size-4 shrink-0 text-wall-muted">
                        <circle cx="10.5" cy="10.5" r="6.5" />
                        <path d="m16 16 5 5" />
                    </svg>
                    <input
                        type="search"
                        value={query}
                        onChange={(e) => setQuery(e.target.value)}
                        placeholder="Search apps"
                        aria-label="Search apps"
                        autoComplete="off"
                        spellCheck={false}
                        className="w-full min-w-0 bg-transparent text-sm text-wall-ink outline-none placeholder:text-wall-muted"
                    />
                </label>
            </div>

            {GROUPS.map((group) => {
                const items = shown.filter((t) => t.group === group.id);
                if (!items.length) return null;
                return (
                    <section key={group.id} aria-labelledby={`group-${group.id}`}>
                        <h2 id={`group-${group.id}`} className="mb-4 text-xs font-semibold tracking-wide text-wall-muted uppercase">
                            {group.title}
                        </h2>
                        <ul className="grid grid-cols-4 gap-x-2 gap-y-7 sm:grid-cols-6 sm:gap-x-4 lg:grid-cols-8">
                            {items.map((tile) => (
                                <li key={tile.id}>
                                    <TileLink tile={tile} />
                                </li>
                            ))}
                        </ul>
                    </section>
                );
            })}

            {!shown.length && <p className="py-12 text-center text-sm text-wall-muted">No apps match “{query.trim()}”.</p>}
            <p role="status" className="sr-only">
                {needle ? `${shown.length} ${shown.length === 1 ? 'app' : 'apps'}` : ''}
            </p>
        </div>
    );
}

function TileLink({ tile }: { tile: Tile }) {
    const label = [tile.title, tile.off && 'off', tile.badge && (tile.badge === '!' ? 'needs attention' : `${tile.badge} waiting`)].filter(Boolean).join(', ');
    return (
        <Link
            href={tile.href}
            title={tile.description}
            aria-label={label}
            className="tile group flex flex-col items-center rounded-2xl outline-offset-4 focus-visible:outline-2 focus-visible:outline-accent"
        >
            <span className="relative">
                <AppIcon
                    name={tile.icon}
                    className={`size-16 rounded-[15px] sm:size-[72px] sm:rounded-[17px] shadow-[0_2px_3px_#0003,0_8px_16px_-8px_#0008] outline outline-1 -outline-offset-1 outline-white/10 transition-transform duration-150 group-active:scale-95 ${tile.off ? 'opacity-45 grayscale' : ''}`}
                />
                {tile.badge && (
                    <span className="absolute -top-1.5 -right-1.5 flex h-5 min-w-5 items-center justify-center rounded-full bg-[#e5484d] px-1.5 text-[11px] font-semibold text-white tabular-nums shadow">
                        {tile.badge}
                    </span>
                )}
            </span>
            <span className="mt-2 max-w-full truncate text-center text-xs font-medium text-wall-ink">{tile.title}</span>
            {tile.off && <span className="text-[10px] text-wall-muted">Off</span>}
        </Link>
    );
}
