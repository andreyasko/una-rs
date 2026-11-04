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
export function AppFrame({ sections, current, onSelect, label, children }: {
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

    const item = (section: Section, compact: boolean) => {
        const active = section.id === current;
        const inner = (
            <>
                <span className={`relative flex size-8 shrink-0 items-center justify-center rounded-lg ${active ? 'bg-accent text-accent-ink' : 'bg-ink/5 text-ink'}`}>
                    <Glyph svg={section.icon} className="size-4.5" />
                    {section.badge && (
                        <span className="absolute -top-1.5 -right-1.5 flex h-4 min-w-4 items-center justify-center rounded-full bg-[#ff3b38] px-1 text-[10px] font-semibold text-white">{section.badge}</span>
                    )}
                </span>
                <span className={compact ? 'line-clamp-2 text-center text-[11px] leading-tight' : 'truncate text-sm'}>{section.title}</span>
            </>
        );
        const cls = `flex w-full rounded-xl outline-offset-2 focus-visible:outline-2 focus-visible:outline-accent ${
            compact ? 'flex-col items-center gap-1 px-1 py-2' : 'h-12 items-center gap-3 px-2'
        } ${active ? 'bg-ink/10 font-semibold' : 'hover:bg-ink/5'}`;
        return section.href ? (
            <Link href={section.href} aria-current={active ? 'page' : undefined} className={cls}>{inner}</Link>
        ) : (
            <button type="button" aria-current={active ? 'page' : undefined} onClick={() => onSelect?.(section.id)} className={cls}>{inner}</button>
        );
    };

    return (
        <div className="md:flex md:items-start md:gap-3">
            {/* Phones: a row of tabs. */}
            <nav aria-label={label} className="mb-4 flex gap-1 overflow-x-auto md:hidden">
                {sections.map((section) => {
                    const active = section.id === current;
                    const cls = `shrink-0 rounded-full px-3 py-1.5 text-sm whitespace-nowrap ${active ? 'bg-ink/10 font-semibold' : 'text-muted hover:bg-ink/5'}`;
                    return section.href ? (
                        <Link key={section.id} href={section.href} aria-current={active ? 'page' : undefined} className={cls}>{section.title}</Link>
                    ) : (
                        <button key={section.id} type="button" aria-current={active ? 'page' : undefined} onClick={() => onSelect?.(section.id)} className={cls}>{section.title}</button>
                    );
                })}
            </nav>
            <nav aria-label={label} className={`glass sticky top-[5.25rem] hidden shrink-0 rounded-3xl p-2 md:block ${collapsed ? 'w-[6.5rem]' : 'w-[6.5rem] lg:w-80'}`}>
                <ul className="space-y-1">
                    {sections.map((section) => (
                        <li key={section.id}>
                            <span className={collapsed ? 'block' : 'block lg:hidden'}>{item(section, true)}</span>
                            {!collapsed && <span className="hidden lg:block">{item(section, false)}</span>}
                        </li>
                    ))}
                </ul>
                <button
                    type="button"
                    onClick={toggle}
                    aria-label={collapsed ? 'Expand the menu' : 'Collapse the menu'}
                    className="mt-2 hidden w-full items-center justify-center rounded-xl py-2 text-muted hover:bg-ink/5 hover:text-ink lg:flex"
                >
                    <Glyph svg={collapsed ? PanelLeftOpen : PanelLeftClose} className="size-4" />
                </button>
            </nav>
            <div className="min-w-0 flex-1">{children}</div>
        </div>
    );
}
