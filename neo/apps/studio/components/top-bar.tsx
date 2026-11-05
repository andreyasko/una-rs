'use client';

import { CircleUser, ExternalLink, LayoutGrid, LogOut, Menu, Monitor, Moon, Search, ShieldCheck, Sun, X } from 'lucide-static';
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
 * Studio's header bar, as UNA draws it (studio/template/menu_top.html and
 * menu_top.css): a 68px glass bar with 12px margins. On the left the home
 * button, a separator and the app's tile and title (or the launcher's
 * search); then the dock of featured, bookmarked and recent apps, right
 * beside the toolbar; then the account menu.
 */
export function TopBar() {
    const pathname = usePathname();
    const launcher = pathname === '/';
    const app = appForPath(pathname);
    return (
        <div className="fixed inset-x-0 top-0 z-40 px-3 pt-3">
            <div className="glass flex h-[4.25rem] items-center rounded-3xl p-4">
                <div className="flex min-w-0 flex-auto items-center pr-[1.125rem]">
                    <Link
                        href="/"
                        aria-label="Home"
                        title="Home"
                        aria-current={launcher ? 'page' : undefined}
                        className="plate halo chrome-focus flex size-9 shrink-0 items-center justify-center rounded-lg"
                    >
                        <Glyph svg={LayoutGrid} className="size-6" />
                    </Link>
                    {launcher ? (
                        <>
                            <Separator />
                            <SearchField />
                        </>
                    ) : app ? (
                        <>
                            <Separator />
                            <Link href={app.href} className="tile chrome-focus flex min-w-0 items-center gap-2 rounded-lg">
                                <span className="plate size-9 shrink-0 overflow-hidden rounded-lg">
                                    <AppIcon name={app.icon} size={38} className="-m-px" />
                                </span>
                                <span className="truncate px-1 text-xl leading-7 font-semibold tracking-[-0.02em] text-ink-strong">{app.title}</span>
                            </Link>
                        </>
                    ) : null}
                </div>
                <Dock />
                <div className="flex shrink-0 items-center gap-x-[1.125rem]">
                    {/* A new page closes the menu. */}
                    <AccountMenu key={pathname} />
                </div>
            </div>
        </div>
    );
}

/** UNA's 2×16px bar between header items, 11px of air on each side. */
function Separator() {
    return <span aria-hidden="true" className="mx-[11px] h-4 w-0.5 shrink-0 rounded-[1px] bg-black/10 dark:bg-white/10" />;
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
        <label className="relative block w-full max-w-80 min-w-48">
            <span className="pointer-events-none absolute inset-y-0 left-0 flex w-9 items-center justify-center text-gray-500 dark:text-gray-400">
                <Glyph svg={Search} className="size-5" />
            </span>
            <input
                ref={input}
                type="text"
                role="searchbox"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                onKeyDown={onKey}
                placeholder="Applications..."
                aria-label="Search apps"
                autoComplete="off"
                spellCheck={false}
                className="h-9 w-full rounded-lg border-0 bg-transparent px-10 text-base sm:text-sm font-medium text-gray-900 outline-none focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent placeholder:text-gray-600 dark:text-gray-100 dark:placeholder:text-gray-400"
            />
            {query && (
                <button
                    type="button"
                    aria-label="Clear search"
                    onClick={() => setQuery('')}
                    className="absolute inset-y-0 right-0 flex w-9 items-center justify-center rounded-lg text-gray-500 hover:bg-gray-200 hover:text-gray-700 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent dark:hover:bg-gray-800 dark:hover:text-gray-300"
                >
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
    if (!pinned.length && !shown.length) return null;
    return (
        <nav aria-label="Dock" className="hidden h-9 shrink-0 items-center md:flex">
            <ul className="flex items-center gap-[1.125rem]">
                {pinned.slice(0, 10).map((tile) => (
                    <DockItem key={tile.id} tile={tile} current={tile.id === current} />
                ))}
                {pinned.length > 0 && shown.length > 0 && <li aria-hidden="true" className="-mx-2 h-4 w-0.5 rounded-[1px] bg-black/10 dark:bg-white/10" />}
                {shown.map((tile) => (
                    <DockItem key={tile.id} tile={tile} current={tile.id === current} />
                ))}
            </ul>
            {/* The divider before the toolbar. */}
            <span aria-hidden="true" className="mx-[11px] h-4 w-0.5 rounded-[1px] bg-black/10 dark:bg-white/10" />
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
                className={`tile plate halo chrome-focus block size-9 overflow-hidden rounded-lg ${tile.off ? 'opacity-40' : ''}`}
            >
                <AppIcon name={tile.icon} size={38} className="-m-px" />
            </Link>
        </li>
    );
}

const THEMES: { value: Theme; label: string; svg: string }[] = [
    { value: 'auto', label: 'Auto', svg: Monitor },
    { value: 'light', label: 'Light', svg: Sun },
    { value: 'dark', label: 'Dark', svg: Moon },
];

/**
 * The account menu, as UNA's (menu_account_popup.html): the name, Visit Web
 * App, Manage Apps, Security, Sign out, and the theme as an icon-only
 * toggle. It grows from the trigger's corner and closes on Escape or a
 * click outside; arrow keys move between items.
 */
function AccountMenu() {
    const { me, signOut } = useSession();
    const { canArrange, setEditing } = useLauncher();
    const [theme, setTheme] = useTheme();
    const [open, setOpen] = useState(false);
    const root = useRef<HTMLDivElement>(null);
    const trigger = useRef<HTMLButtonElement>(null);
    const pathname = usePathname();
    const router = useRouter();

    useEffect(() => {
        if (!open) return;
        const close = (event: MouseEvent | globalThis.KeyboardEvent) => {
            if (event instanceof globalThis.KeyboardEvent) {
                if (event.key === 'Escape') {
                    setOpen(false);
                    trigger.current?.focus();
                }
                return;
            }
            if (!root.current?.contains(event.target as Node)) setOpen(false);
        };
        document.addEventListener('mousedown', close);
        document.addEventListener('keydown', close);
        root.current?.querySelector<HTMLElement>('[role=menuitem]')?.focus();
        return () => {
            document.removeEventListener('mousedown', close);
            document.removeEventListener('keydown', close);
        };
    }, [open]);

    if (!me) return null;
    const profile = me.profiles.find((p) => p.id === me.active_profile_id) ?? me.profiles[0];
    const name = profile?.display_name ?? me.account.email;
    const site = process.env.NEXT_PUBLIC_SITE_URL;
    const row = 'flex h-9 w-full items-center gap-3 rounded-lg px-2.5 text-left text-sm whitespace-nowrap text-gray-800 hover:bg-black/5 hover:text-black focus-visible:bg-black/5 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent active:bg-blue-500/10 dark:text-gray-200 dark:hover:bg-white/5 dark:hover:text-white dark:focus-visible:bg-white/5';
    const icon = 'size-5 opacity-70';

    /** ↑ and ↓ move between the menu's items (the theme choices too), Home and End jump. */
    const onKey = (event: KeyboardEvent<HTMLDivElement>) => {
        const items = [...(root.current?.querySelectorAll<HTMLElement>('[role=menuitem], [role=menuitemradio]') ?? [])];
        const at = items.indexOf(document.activeElement as HTMLElement);
        const go = (i: number) => items[(i + items.length) % items.length]?.focus();
        if (event.key === 'ArrowDown') go(at + 1);
        else if (event.key === 'ArrowUp') go(at - 1);
        else if (event.key === 'Home') go(0);
        else if (event.key === 'End') go(items.length - 1);
        else return;
        event.preventDefault();
    };

    return (
        <div ref={root} className="relative">
            <button
                ref={trigger}
                type="button"
                aria-haspopup="menu"
                aria-expanded={open}
                aria-label="Menu"
                title="Menu"
                onClick={() => setOpen((o) => !o)}
                className="plate halo chrome-focus flex size-9 items-center justify-center rounded-lg"
            >
                <Glyph svg={Menu} className="size-6" />
            </button>
            {open && (
                <div
                    role="menu"
                    aria-label="Account"
                    onKeyDown={onKey}
                    className="pop-in absolute right-0 mt-4 min-w-48 origin-top-right rounded-xl bg-panel p-1 ring-1 ring-white/50 ring-inset smooth-shadow-lg dark:ring-white/5"
                >
                    <div className="mb-1 flex h-9 items-center gap-3 border-b border-black/10 px-2.5 pb-1 text-sm font-semibold text-gray-900 dark:border-white/10 dark:text-white">
                        <Glyph svg={CircleUser} className={icon} />
                        <span className="max-w-56 truncate">{name}</span>
                    </div>
                    {site && (
                        <a role="menuitem" href={site} className={row}>
                            <Glyph svg={ExternalLink} className={icon} /> Visit Web App
                        </a>
                    )}
                    {canArrange && pathname === '/' && (
                        <button
                            role="menuitem"
                            type="button"
                            className={row}
                            onClick={() => {
                                setOpen(false);
                                setEditing(true);
                            }}
                        >
                            <Glyph svg={LayoutGrid} className={icon} /> Manage Apps
                        </button>
                    )}
                    <Link role="menuitem" href="/security" className={row}>
                        <Glyph svg={ShieldCheck} className={icon} /> Security
                    </Link>
                    <button role="menuitem" type="button" onClick={() => void signOut()} className={row}>
                        <Glyph svg={LogOut} className={icon} /> Sign out
                    </button>
                    <div className="mt-1 flex h-9 items-center justify-between gap-3 border-t border-black/10 px-2.5 pt-1 text-sm text-gray-800 dark:border-white/10 dark:text-gray-200">
                        <span id="theme-label">Theme</span>
                        <div role="group" aria-labelledby="theme-label" className="flex rounded-full bg-black/5 p-0.5 dark:bg-white/5">
                            {THEMES.map((t) => (
                                <button
                                    key={t.value}
                                    type="button"
                                    role="menuitemradio"
                                    aria-checked={theme === t.value}
                                    aria-label={t.label}
                                    title={t.label}
                                    onClick={() => setTheme(t.value)}
                                    className={`flex size-7 items-center justify-center rounded-full transition-colors duration-150 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent ${theme === t.value ? 'bg-white text-gray-900 smooth-shadow-xs dark:bg-white/10 dark:text-white' : 'text-gray-500 hover:text-gray-900 dark:text-gray-400 dark:hover:text-white'}`}
                                >
                                    <Glyph svg={t.svg} className="size-4" />
                                </button>
                            ))}
                        </div>
                    </div>
                </div>
            )}
        </div>
    );
}
