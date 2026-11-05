'use client';

import { Bookmark, ChevronLeft, ChevronRight, Pin } from 'lucide-static';
import Link from 'next/link';
import { useEffect, useRef, useState } from 'react';
import { AppIcon } from '@/components/app-icon';
import { Glyph } from '@/components/glyph';
import { Button } from '@/components/ui';
import { matching, useLauncher, type Tile } from '@/lib/launcher';

const LONG_PRESS_MS = 1000;

/**
 * The launcher: every app the viewer may open, in one grid in the site's
 * order. Search (in the top bar) narrows it by the start of a title and
 * Enter opens the first match. Arranging (a long press, or the account
 * menu) lets admins drag apps or move them with the arrow buttons, and
 * everyone pin them to their dock.
 */
export default function Launcher() {
    const { tiles, query, editing, setEditing, move } = useLauncher();
    const [dragged, setDragged] = useState<string | null>(null);
    const [announce, setAnnounce] = useState('');
    const shown = matching(tiles, query);
    const first = query.trim() ? shown[0]?.id : undefined;

    useEffect(() => {
        if (!editing) return;
        const onKey = (event: KeyboardEvent) => {
            if (event.key === 'Escape') setEditing(false);
        };
        window.addEventListener('keydown', onKey);
        return () => window.removeEventListener('keydown', onKey);
    }, [editing, setEditing]);
    useEffect(() => () => setEditing(false), [setEditing]);

    const moveBy = async (tile: Tile, delta: number) => {
        const at = tiles.findIndex((t) => t.id === tile.id);
        await move(tile.id, at + delta);
        setAnnounce(`${tile.title} moved to position ${Math.max(1, Math.min(tiles.length, at + delta + 1))}`);
    };

    return (
        <div className="pt-3 sm:pt-4 lg:pt-5">
            <ul role="list" aria-label="Apps" className="flex flex-wrap justify-center">
                {shown.map((tile, index) => (
                    <li
                        key={tile.id}
                        className={`p-3 sm:p-4 lg:p-5 ${dragged === tile.id ? 'opacity-40' : ''}`}
                        draggable={editing}
                        onDragStart={(e) => {
                            setDragged(tile.id);
                            e.dataTransfer.effectAllowed = 'move';
                        }}
                        onDragEnd={() => setDragged(null)}
                        onDragOver={(e) => {
                            if (editing && dragged) e.preventDefault();
                        }}
                        onDrop={(e) => {
                            e.preventDefault();
                            if (dragged && dragged !== tile.id) void move(dragged, tiles.findIndex((t) => t.id === tile.id));
                            setDragged(null);
                        }}
                    >
                        <TileView tile={tile} picked={tile.id === first} wobble={editing ? (index % 2 ? 'wobble-a' : 'wobble-b') : ''} onMove={(d) => void moveBy(tile, d)} />
                    </li>
                ))}
            </ul>
            {!shown.length && <p className="py-16 text-center text-sm text-muted">No apps start with “{query.trim()}”.</p>}
            <p role="status" className="sr-only">
                {announce || (query.trim() ? `${shown.length} ${shown.length === 1 ? 'app' : 'apps'}` : '')}
            </p>
            {editing && (
                <div className="fixed inset-x-0 bottom-4 z-40 flex justify-center">
                    <div className="flex items-center gap-3 rounded-full bg-white/90 py-1 pr-1 pl-4 text-sm font-medium text-gray-800 smooth-shadow-lg ring-1 ring-black/5 dark:bg-[#1a1a1a]/90 dark:text-gray-200 dark:ring-white/20">
                        Manage Apps
                        <Button tone="primary" size="mini" className="rounded-full" onClick={() => setEditing(false)}>
                            Done
                        </Button>
                    </div>
                </div>
            )}
        </div>
    );
}

function TileView({ tile, picked, wobble, onMove }: { tile: Tile; picked: boolean; wobble: string; onMove: (delta: number) => void }) {
    const { editing, setEditing, canArrange, bookmarks, featured, toggleBookmark, toggleFeatured } = useLauncher();
    const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
    const pressed = useRef(false);
    const label = [tile.title, tile.off && 'off', tile.badge && (tile.badge === '!' ? 'needs attention' : `${tile.badge} waiting`)].filter(Boolean).join(', ');
    const startPress = () => {
        pressed.current = false;
        timer.current = setTimeout(() => {
            pressed.current = true;
            setEditing(true);
        }, LONG_PRESS_MS);
    };
    const endPress = () => {
        if (timer.current) clearTimeout(timer.current);
    };
    const bookmarked = bookmarks.includes(tile.id);
    const isFeatured = featured.includes(tile.id);
    const action = 'flex size-8 items-center justify-center rounded-2xl border border-black/10 bg-gray-200 text-gray-600 hover:text-gray-900 dark:border-white/10 dark:bg-gray-800 dark:text-gray-400 dark:hover:text-white';

    return (
        <div className={`relative flex w-[4.5rem] flex-col items-center ${wobble}`}>
            <Link
                href={tile.href}
                title={tile.description}
                aria-label={label}
                onPointerDown={startPress}
                onPointerUp={endPress}
                onPointerLeave={endPress}
                onContextMenu={(e) => editing && e.preventDefault()}
                onClick={(e) => {
                    // In edit mode, and right after the long press that opened it, tiles don't open.
                    if (editing || pressed.current) e.preventDefault();
                    pressed.current = false;
                }}
                className={`tile relative rounded-2xl transition duration-300 focus-visible:scale-105 focus-visible:shadow-[0_0_0_3px_var(--bg-launcher),0_0_0_8px_var(--accent)] focus-visible:outline-none ${
                    editing ? '' : 'hover:scale-105 hover:shadow-[0_0_0_0.5rem_rgb(0_0_0/0.05)] active:scale-100 active:opacity-80 dark:hover:shadow-[0_0_0_0.5rem_rgb(255_255_255/0.05)]'
                } ${picked ? 'scale-105 shadow-[0_0_0_0.5rem_rgb(0_0_0/0.05)] dark:shadow-[0_0_0_0.5rem_rgb(255_255_255/0.05)]' : ''}`}
            >
                <span className={`tile-art smooth-shadow-md block size-[4.5rem] ${tile.off ? 'opacity-40' : ''}`}>
                    <AppIcon name={tile.icon} className="size-[4.5rem] rounded-2xl" />
                </span>
                {tile.badge && !editing && (
                    <span className="absolute -top-4 -right-4 flex size-9 items-center justify-center rounded-[1.25rem] border-2 border-black/10 bg-[#ff3b38] text-base leading-8 font-semibold text-white tabular-nums">
                        {tile.badge}
                    </span>
                )}
            </Link>
            <span className="mt-3 w-[4.5rem] truncate text-center text-xs text-black/70 dark:text-white/70">{tile.title}</span>
            {editing && (
                <>
                    <div className="absolute -top-4 -left-4 flex flex-col gap-1">
                        <button type="button" aria-label={bookmarked ? `Unpin ${tile.title} from your dock` : `Pin ${tile.title} to your dock`} aria-pressed={bookmarked} onClick={() => void toggleBookmark(tile.id)} className={action}>
                            <Glyph svg={Bookmark} className={`size-5 ${bookmarked ? 'text-blue-600 dark:text-blue-400' : ''}`} />
                        </button>
                        {canArrange && (
                            <button type="button" aria-label={isFeatured ? `Stop featuring ${tile.title}` : `Feature ${tile.title} in everyone's dock`} aria-pressed={isFeatured} onClick={() => void toggleFeatured(tile.id)} className={action}>
                                <Glyph svg={Pin} className={`size-5 ${isFeatured ? 'text-blue-600 dark:text-blue-400' : ''}`} />
                            </button>
                        )}
                    </div>
                    {canArrange && (
                        <div className="absolute -top-4 -right-4 flex flex-col gap-1">
                            <button type="button" aria-label={`Move ${tile.title} left`} onClick={() => onMove(-1)} className={action}>
                                <Glyph svg={ChevronLeft} className="size-5" />
                            </button>
                            <button type="button" aria-label={`Move ${tile.title} right`} onClick={() => onMove(1)} className={action}>
                                <Glyph svg={ChevronRight} className="size-5" />
                            </button>
                        </div>
                    )}
                </>
            )}
        </div>
    );
}
