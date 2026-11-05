'use client';

import { PanelLeftClose, PanelLeftOpen } from 'lucide-static';
import Link from 'next/link';
import { useState, type ReactNode } from 'react';
import { Glyph } from './glyph';

export type Section = {
    id: string;
    title: string;
    /** A Lucide glyph from `lucide-static`. */
    icon: string;
    /** A page of its own; without one the section is a button. */
    href?: string;
    badge?: string;
};

const COLLAPSED_KEY = 'studio.side-collapsed';

/**
 * An app with sections, as UNA's Studio draws one: a translucent side menu
 * of sections with their icons beside the content. Below 1024px (or when
 * collapsed) the menu is an icon strip, and on phones a row of tabs.
 */
export function AppFrame({ sections, current, onSelect, label: ariaLabel, children }: {
    sections: Section[];
    current: string | undefined;
    onSelect?: (id: string) => void;
    label: string;
    children: ReactNode;
}) {
    // Studio draws apps only in the browser, once the session is known.
    const [collapsed, setCollapsed] = useState(() => {
        try {
            return localStorage.getItem(COLLAPSED_KEY) === '1';
        } catch {
            return false;
        }
    });
    const toggle = () => {
        setCollapsed(!collapsed);
        try {
            localStorage.setItem(COLLAPSED_KEY, collapsed ? '0' : '1');
        } catch {
            // The choice lasts until the page reloads.
        }
    };
    if (sections.length < 2) return <div className="min-w-0">{children}</div>;

    /** The section's 36px tile: a plate with a 24px glyph, as UNA's side menu draws it. */
    const tile = (section: Section) => (
        <span className="plate flex size-9 shrink-0 items-center justify-center rounded-lg">
            <Glyph svg={section.icon} className="size-6" />
        </span>
    );
    const label = (section: Section) => (
        <>
            {section.title}
            {section.badge && <span className="ml-1 font-normal text-gray-600 dark:text-gray-400">({section.badge})</span>}
        </>
    );
    const link = (section: Section, cls: string, children: ReactNode) => {
        const active = section.id === current;
        return section.href ? (
            <Link href={section.href} aria-current={active ? 'page' : undefined} className={cls}>{children}</Link>
        ) : (
            <button type="button" aria-current={active ? 'page' : undefined} onClick={() => onSelect?.(section.id)} className={cls}>{children}</button>
        );
    };
    const state = (section: Section) =>
        section.id === current
            ? 'bg-black/10 font-semibold text-gray-900 dark:bg-white/10 dark:text-white'
            : 'text-gray-800 hover:bg-black/5 dark:text-gray-200 dark:hover:bg-white/5';
    const focus = 'focus-visible:outline-none focus-visible:ring-[0.3125rem] focus-visible:ring-inset focus-visible:ring-blue-500';
    const row = (section: Section) =>
        link(section, `flex h-[3.25rem] w-full items-center gap-3 rounded-2xl p-2 text-base font-medium transition-colors duration-300 ${focus} ${state(section)}`, (
            <>
                {tile(section)}
                <span className="truncate">{label(section)}</span>
            </>
        ));
    const square = (section: Section) =>
        link(section, `flex size-[5.5rem] flex-col items-center justify-center gap-1 rounded-2xl p-1 text-xs leading-4 font-medium transition-colors duration-300 ${focus} ${state(section)}`, (
            <>
                {tile(section)}
                <span className="line-clamp-2 text-center">{label(section)}</span>
            </>
        ));

    return (
        <div className="md:flex md:items-start md:gap-3">
            {/* Phones: a scrolling row of tiles; the current one shows its name. */}
            <nav aria-label={ariaLabel} className="glass mb-3 flex gap-0.5 overflow-x-auto rounded-3xl p-2 md:hidden">
                {sections.map((section) => (
                    <span key={section.id} className="shrink-0">
                        {link(section, `flex h-[3.25rem] items-center gap-2 rounded-2xl p-2 text-base font-medium ${focus} ${state(section)}`, (
                            <>
                                {tile(section)}
                                {section.id === current ? <span className="pr-1 whitespace-nowrap">{label(section)}</span> : <span className="sr-only">{section.title}</span>}
                            </>
                        ))}
                    </span>
                ))}
            </nav>
            <nav
                aria-label={ariaLabel}
                className={`glass sticky top-[5.75rem] hidden h-[calc(100vh-6.5rem)] shrink-0 overflow-y-auto rounded-3xl p-2 transition-[width] duration-200 md:block ${collapsed ? 'w-[6.5rem]' : 'w-[6.5rem] lg:w-80'}`}
            >
                <ul className="space-y-0.5">
                    {sections.map((section) => (
                        <li key={section.id}>
                            <span className={collapsed ? 'block' : 'block lg:hidden'}>{square(section)}</span>
                            {!collapsed && <span className="hidden lg:block">{row(section)}</span>}
                        </li>
                    ))}
                </ul>
                <button
                    type="button"
                    onClick={toggle}
                    aria-label={collapsed ? 'Expand the menu' : 'Collapse the menu'}
                    className="mt-2 hidden w-full items-center justify-center rounded-2xl py-2 text-gray-500 hover:bg-black/5 hover:text-gray-900 lg:flex dark:hover:bg-white/5 dark:hover:text-white"
                >
                    <Glyph svg={collapsed ? PanelLeftOpen : PanelLeftClose} className="size-5" />
                </button>
            </nav>
            <div className="min-w-0 flex-1">{children}</div>
        </div>
    );
}
