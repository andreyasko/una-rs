'use client';

import { ArrowUpRight, LayoutGrid, LogOut, Monitor, Moon, Search, ShieldCheck, Sun, X } from 'lucide-static';
import Link from 'next/link';
import { usePathname, useRouter } from 'next/navigation';
import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { AppIcon } from './app-icon';
import { Glyph } from './glyph';
import { appForPath } from '@/lib/apps';
import { matching, useLauncher } from '@/lib/launcher';
import { useSession } from '@/lib/session';
import { useTheme, type Theme } from '@/lib/theme';

/**
 * Studio's floating bar: the launcher button, then the search (on the
 * launcher) or the app's tile and title; the dock of featured, bookmarked
 * and recent apps; and the account menu.
 */
export function TopBar() {
    const pathname = usePathname();
    const launcher = pathname === '/';
    const app = appForPath(pathname);
    return (
        <div className="fixed inset-x-0 top-0 z-40 px-3 pt-3">
            <div className="glass mx-auto flex h-14 max-w-7xl items-center gap-3 rounded-3xl px-3">
                <Link href="/" aria-label="Launcher" title="Launcher" aria-current={launcher ? 'page' : undefined} className="tile shrink-0 rounded-lg outline-offset-2 focus-visible:outline-2 focus-visible:outline-accent">
                    <AppIcon name="home" size={32} className="transition-transform hover:scale-105" />
                </Link>
                <span aria-hidden="true" className="h-4 w-0.5 shrink-0 rounded-full bg-ink/15" />
                {launcher ? (
                    <SearchField />
                ) : app ? (
                    <Link href={app.href} className="tile flex min-w-0 items-center gap-2 rounded-lg pr-1 outline-offset-2 focus-visible:outline-2 focus-visible:outline-accent">
                        <AppIcon name={app.icon} size={32} />
                        <h1 className="truncate text-lg font-semibold">{app.title}</h1>
                    </Link>
                ) : null}
                <Dock />
                <div className="ml-auto shrink-0">
                    {/* A new page closes the menu. */}
                    <AccountMenu key={pathname} />
                </div>
            </div>
        </div>
    );
}

/** The launcher's search: prefix matches, the first one opens on Enter. */
function SearchField() {
    const { tiles, query, setQuery } = useLauncher();
    const router = useRouter();
    const input = useRef<HTMLInputElement>(null);
    useEffect(() => {
        if (window.matchMedia('(min-width: 768px)').matches) input.current?.focus();
    }, []);
    const onKey = (event: KeyboardEvent<HTMLInputElement>) => {
        if (event.key === 'Enter') {
            const first = matching(tiles, query)[0];
            if (query.trim() && first) router.push(first.href);
        } else if (event.key === 'Escape') {
            if (query) setQuery('');
            else input.current?.blur();
        }
    };
    return (
        <label className="flex h-9 w-full max-w-80 min-w-0 items-center gap-2 rounded-xl bg-ink/5 px-3 focus-within:outline-2 focus-within:outline-accent">
            <Glyph svg={Search} className="size-4 text-muted" />
            <input
                ref={input}
                type="text"
                role="searchbox"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                onKeyDown={onKey}
                placeholder="Search apps"
                aria-label="Search apps"
                autoComplete="off"
                spellCheck={false}
                className="w-full min-w-0 bg-transparent text-sm outline-none placeholder:text-muted"
            />
            {query && (
                <button type="button" aria-label="Clear search" onClick={() => setQuery('')} className="text-muted hover:text-ink">
                    <Glyph svg={X} className="size-4" />
                </button>
            )}
        </label>
    );
}

/** Featured and bookmarked apps, then the last ones opened, at most ten. */
function Dock() {
    const { byId, featured, bookmarks, recent } = useLauncher();
    const pathname = usePathname();
    const current = appForPath(pathname)?.id;
    const pinned = [...new Set([...featured, ...bookmarks])].map(byId).filter((t) => t !== undefined);
    const recentTiles = recent.filter((id) => !pinned.some((t) => t.id === id)).map(byId).filter((t) => t !== undefined);
    const room = Math.max(0, 10 - pinned.length);
    const shown = recentTiles.slice(0, room);
    if (!pinned.length && !shown.length) return <div className="flex-1" />;
    return (
        <nav aria-label="Dock" className="hidden flex-1 justify-center md:flex">
            <ul className="flex items-center gap-2">
                {pinned.slice(0, 10).map((tile) => (
                    <DockItem key={tile.id} tile={tile} current={tile.id === current} />
                ))}
                {pinned.length > 0 && shown.length > 0 && <li aria-hidden="true" className="h-6 w-px bg-ink/15" />}
                {shown.map((tile) => (
                    <DockItem key={tile.id} tile={tile} current={tile.id === current} />
                ))}
            </ul>
        </nav>
    );
}

function DockItem({ tile, current }: { tile: NonNullable<ReturnType<ReturnType<typeof useLauncher>['byId']>>; current: boolean }) {
    return (
        <li>
            <Link
                href={tile.href}
                title={tile.title}
                aria-label={tile.title}
                aria-current={current ? 'page' : undefined}
                className={`tile block rounded-lg outline-offset-2 focus-visible:outline-2 focus-visible:outline-accent ${current ? 'ring-2 ring-accent ring-offset-1 ring-offset-transparent' : ''}`}
            >
                <AppIcon name={tile.icon} size={32} className={`transition-transform hover:scale-110 ${tile.off ? 'opacity-40' : ''}`} />
            </Link>
        </li>
    );
}

const THEMES: { value: Theme; label: string; svg: string }[] = [
    { value: 'auto', label: 'Auto', svg: Monitor },
    { value: 'light', label: 'Light', svg: Sun },
    { value: 'dark', label: 'Dark', svg: Moon },
];

/** Who's signed in, the site, arranging the launcher, the theme and signing out. */
function AccountMenu() {
    const { me, signOut } = useSession();
    const { canArrange, setEditing } = useLauncher();
    const [theme, setTheme] = useTheme();
    const [open, setOpen] = useState(false);
    const root = useRef<HTMLDivElement>(null);
    const pathname = usePathname();
    const router = useRouter();

    useEffect(() => {
        if (!open) return;
        const close = (event: MouseEvent | globalThis.KeyboardEvent) => {
            if (event instanceof globalThis.KeyboardEvent ? event.key === 'Escape' : !root.current?.contains(event.target as Node)) setOpen(false);
        };
        document.addEventListener('mousedown', close);
        document.addEventListener('keydown', close);
        return () => {
            document.removeEventListener('mousedown', close);
            document.removeEventListener('keydown', close);
        };
    }, [open]);

    if (!me) return null;
    const profile = me.profiles.find((p) => p.id === me.active_profile_id) ?? me.profiles[0];
    const name = profile?.display_name ?? me.account.email;
    const initial = name.trim().charAt(0).toUpperCase() || '?';
    const site = process.env.NEXT_PUBLIC_SITE_URL;
    const item = 'flex w-full items-center gap-3 px-4 py-2 text-left text-sm hover:bg-ink/5';

    return (
        <div ref={root} className="relative">
            <button
                type="button"
                aria-haspopup="menu"
                aria-expanded={open}
                aria-label={`Account: ${name}`}
                onClick={() => setOpen((o) => !o)}
                className="flex items-center gap-2 rounded-full p-0.5 outline-offset-2 hover:bg-ink/5 focus-visible:outline-2 focus-visible:outline-accent sm:pr-3"
            >
                <span aria-hidden="true" className="flex size-8 items-center justify-center rounded-full bg-accent text-sm font-semibold text-accent-ink">{initial}</span>
                <span className="hidden max-w-40 truncate text-sm sm:inline">{name}</span>
            </button>
            {open && (
                <div role="menu" className="absolute right-0 mt-3 w-72 overflow-hidden rounded-2xl border border-line bg-panel py-1 text-ink shadow-xl">
                    <div className="border-b border-line px-4 py-3">
                        <div className="truncate text-sm font-medium">{name}</div>
                        <div className="truncate text-xs text-muted">{me.account.email}</div>
                    </div>
                    {site && (
                        <a role="menuitem" href={site} className={item}>
                            <Glyph svg={ArrowUpRight} className="size-4 text-muted" /> Site
                        </a>
                    )}
                    {canArrange && (
                        <button
                            role="menuitem"
                            type="button"
                            className={item}
                            onClick={() => {
                                setOpen(false);
                                if (pathname !== '/') router.push('/');
                                setEditing(true);
                            }}
                        >
                            <Glyph svg={LayoutGrid} className="size-4 text-muted" /> Arrange apps
                        </button>
                    )}
                    <Link role="menuitem" href="/security" className={item}>
                        <Glyph svg={ShieldCheck} className="size-4 text-muted" /> Security
                    </Link>
                    <button role="menuitem" type="button" onClick={() => void signOut()} className={item}>
                        <Glyph svg={LogOut} className="size-4 text-muted" /> Sign out
                    </button>
                    <div className="mt-1 border-t border-line px-4 pt-3 pb-2">
                        <div id="theme-label" className="mb-2 text-xs text-muted">Theme</div>
                        <div role="radiogroup" aria-labelledby="theme-label" className="grid grid-cols-3 gap-1 rounded-xl bg-ink/5 p-1">
                            {THEMES.map((t) => (
                                <button
                                    key={t.value}
                                    type="button"
                                    role="radio"
                                    aria-checked={theme === t.value}
                                    onClick={() => setTheme(t.value)}
                                    className={`flex items-center justify-center gap-1.5 rounded-lg py-1.5 text-xs ${theme === t.value ? 'bg-panel font-medium shadow-sm' : 'text-muted hover:text-ink'}`}
                                >
                                    <Glyph svg={t.svg} className="size-3.5" /> {t.label}
                                </button>
                            ))}
                        </div>
                    </div>
                </div>
            )}
        </div>
    );
}
