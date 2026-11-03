'use client';

import Link from 'next/link';
import { usePathname, useRouter } from 'next/navigation';
import { useEffect, useState } from 'react';
import { Button, Loading } from '@/components/ui';
import { ADMIN, MODERATE, can, useSession } from '@/lib/session';

type NavItem = { href: string; label: string; needs: string | null };

const NAV: { section: string; items: NavItem[] }[] = [
    {
        section: 'Site',
        items: [
            { href: '/', label: 'Overview', needs: null },
            { href: '/settings', label: 'Settings', needs: ADMIN },
            { href: '/modules', label: 'Modules', needs: ADMIN },
            { href: '/permissions', label: 'Permissions', needs: ADMIN },
        ],
    },
    {
        section: 'Layout',
        items: [
            { href: '/pages', label: 'Pages', needs: ADMIN },
            { href: '/menus', label: 'Menus', needs: ADMIN },
        ],
    },
    {
        section: 'People',
        items: [
            { href: '/moderation', label: 'Moderation', needs: MODERATE },
            { href: '/audit', label: 'Audit log', needs: ADMIN },
        ],
    },
    {
        section: 'You',
        items: [{ href: '/security', label: 'Security', needs: null }],
    },
];

export default function StudioLayout({ children }: { children: React.ReactNode }) {
    const { me, signOut } = useSession();
    const router = useRouter();
    const pathname = usePathname();
    const [menuOpen, setMenuOpen] = useState(false);

    useEffect(() => {
        if (me === null) router.replace('/login');
    }, [me, router]);

    useEffect(() => setMenuOpen(false), [pathname]);

    if (!me) {
        return (
            <main className="p-8">
                <Loading />
            </main>
        );
    }

    if (!can(me, ADMIN) && !can(me, MODERATE)) {
        return (
            <main className="mx-auto max-w-md space-y-4 p-8">
                <h1 className="text-lg font-semibold">No access</h1>
                <p className="text-sm text-muted">This account can’t administer or moderate the site. Sign in with another account.</p>
                <Button onClick={() => void signOut()}>Sign out</Button>
            </main>
        );
    }

    const active = (href: string) => (href === '/' ? pathname === '/' : pathname === href || pathname.startsWith(`${href}/`));
    const profile = me.profiles.find((p) => p.id === me.active_profile_id) ?? me.profiles[0];

    return (
        <div className="min-h-screen lg:grid lg:grid-cols-[15rem_1fr]">
            <header className="flex items-center justify-between border-b border-line bg-panel px-4 py-3 lg:hidden">
                <span className="font-semibold">Studio</span>
                <Button aria-expanded={menuOpen} aria-controls="studio-nav" onClick={() => setMenuOpen((open) => !open)}>
                    Menu
                </Button>
            </header>
            <nav
                id="studio-nav"
                aria-label="Studio"
                className={`${menuOpen ? 'block' : 'hidden'} border-b border-line bg-panel lg:sticky lg:top-0 lg:block lg:h-screen lg:overflow-y-auto lg:border-r lg:border-b-0`}
            >
                <div className="hidden px-5 pt-5 pb-2 font-semibold lg:block">Studio</div>
                <div className="space-y-5 p-3">
                    {NAV.map(({ section, items }) => {
                        const visible = items.filter((item) => item.needs === null || can(me, item.needs));
                        if (!visible.length) return null;
                        return (
                            <div key={section}>
                                <div className="px-2 pb-1 text-xs font-medium text-muted">{section}</div>
                                <ul className="space-y-0.5">
                                    {visible.map((item) => (
                                        <li key={item.href}>
                                            <Link
                                                href={item.href}
                                                aria-current={active(item.href) ? 'page' : undefined}
                                                className={`block rounded-md px-2 py-1.5 text-sm ${active(item.href) ? 'bg-bg font-medium text-ink' : 'text-muted hover:bg-bg hover:text-ink'}`}
                                            >
                                                {item.label}
                                            </Link>
                                        </li>
                                    ))}
                                </ul>
                            </div>
                        );
                    })}
                </div>
                <div className="border-t border-line p-4 text-sm">
                    <div className="truncate font-medium">{profile?.display_name ?? me.account.email}</div>
                    <div className="truncate text-xs text-muted">{me.account.email}</div>
                    <Button className="mt-3 w-full" onClick={() => void signOut()}>
                        Sign out
                    </Button>
                </div>
            </nav>
            <main className="min-w-0 p-4 sm:p-6 lg:p-8">
                <div className="mx-auto max-w-5xl">{children}</div>
            </main>
        </div>
    );
}
