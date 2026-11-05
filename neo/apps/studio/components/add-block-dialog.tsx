'use client';

import { Search, X } from 'lucide-static';
import { useEffect, useMemo, useRef, useState } from 'react';
import type { Schema } from '@/lib/api';
import { humanize } from '@/lib/apps';
import { Glyph } from './glyph';

type BlockType = Schema<'BlockType'>;

/**
 * Picks a block type to add, as UNA's builder does: types grouped by the
 * module that offers them, each with what it shows. A modal: Escape, a
 * click outside or Cancel closes it.
 */
export function AddBlockDialog({ types, cell, onAdd, onClose }: {
    types: BlockType[];
    cell: string;
    onAdd: (kind: string) => void;
    onClose: () => void;
}) {
    const [query, setQuery] = useState('');
    const panel = useRef<HTMLDivElement>(null);
    const input = useRef<HTMLInputElement>(null);

    useEffect(() => {
        input.current?.focus();
        const onKey = (event: KeyboardEvent) => {
            if (event.key === 'Escape') onClose();
        };
        document.addEventListener('keydown', onKey);
        return () => document.removeEventListener('keydown', onKey);
    }, [onClose]);

    const groups = useMemo(() => {
        const q = query.trim().toLowerCase();
        const shown = types.filter((t) => !q || `${t.kind} ${t.description} ${t.module}`.toLowerCase().includes(q));
        const byModule = new Map<string, BlockType[]>();
        for (const t of shown) byModule.set(t.module, [...(byModule.get(t.module) ?? []), t]);
        return [...byModule.entries()].sort(([a], [b]) => (a === 'layout' ? -1 : b === 'layout' ? 1 : a.localeCompare(b)));
    }, [types, query]);

    return (
        <div
            className="fixed inset-0 z-50 flex items-start justify-center bg-white/70 p-2 pt-[10vh] dark:bg-black/60"
            onMouseDown={(e) => {
                if (!panel.current?.contains(e.target as Node)) onClose();
            }}
        >
            <div
                ref={panel}
                role="dialog"
                aria-modal="true"
                aria-label={`Add a block to ${cell}`}
                className="pop-in flex max-h-[80vh] w-full max-w-[50rem] flex-col overflow-hidden rounded-3xl bg-white ring-1 ring-white/50 ring-inset smooth-shadow-lg dark:bg-[#1a1a1a] dark:ring-white/5"
            >
                <div className="flex items-center gap-3 border-b border-black/10 p-4 dark:border-white/10">
                    <h2 className="flex-1 text-xl leading-8 font-semibold text-gray-900 dark:text-white">Add a block to {humanize(cell)}</h2>
                    <button type="button" aria-label="Close" onClick={onClose} className="flex size-8 items-center justify-center rounded-lg text-gray-500 hover:bg-black/5 hover:text-gray-900 dark:hover:bg-white/5 dark:hover:text-white">
                        <Glyph svg={X} className="size-5" />
                    </button>
                </div>
                <div className="border-b border-black/5 p-4 dark:border-white/5">
                    <label className="relative block">
                        <span className="pointer-events-none absolute inset-y-0 left-0 flex w-9 items-center justify-center text-gray-500">
                            <Glyph svg={Search} className="size-4" />
                        </span>
                        <input
                            ref={input}
                            type="search"
                            value={query}
                            onChange={(e) => setQuery(e.target.value)}
                            placeholder="Find a block…"
                            aria-label="Find a block"
                            className="field h-9 w-full rounded-lg pr-3 pl-9 text-sm font-medium"
                        />
                    </label>
                </div>
                <div className="space-y-5 overflow-y-auto p-4">
                    {groups.map(([module, list]) => (
                        <section key={module}>
                            <h3 className="mb-2 px-1 text-xs font-medium tracking-wide text-gray-500 uppercase">{module === 'layout' ? 'Content' : humanize(module)}</h3>
                            <ul className="grid gap-2 sm:grid-cols-2">
                                {list.map((t) => (
                                    <li key={t.kind}>
                                        <button
                                            type="button"
                                            onClick={() => onAdd(t.kind)}
                                            className="flex w-full items-start gap-3 rounded-2xl border border-gray-200 bg-white p-2.5 text-left shadow-[0_1px_2px_rgba(0,0,0,0.05)] hover:border-gray-300 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500 dark:border-gray-800 dark:bg-black dark:hover:border-gray-700"
                                        >
                                            <span className="flex size-10 shrink-0 items-center justify-center rounded-lg bg-[#323c46] text-xs font-semibold text-white uppercase">
                                                {t.kind.split('.')[1]?.slice(0, 2) ?? '?'}
                                            </span>
                                            <span className="min-w-0">
                                                <span className="block truncate text-sm leading-5 font-semibold tracking-[-0.4px] text-gray-900 dark:text-white">{humanize(t.kind.split('.')[1] ?? t.kind)}</span>
                                                <span className="line-clamp-2 text-xs text-gray-500 dark:text-gray-400">{t.description}</span>
                                            </span>
                                        </button>
                                    </li>
                                ))}
                            </ul>
                        </section>
                    ))}
                    {!groups.length && <p className="py-8 text-center text-sm text-gray-500">No block matches “{query.trim()}”.</p>}
                </div>
            </div>
        </div>
    );
}
