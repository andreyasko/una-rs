'use client';

import Link from 'next/link';
import { usePathname, useRouter } from 'next/navigation';
import { useEffect, useRef, useState } from 'react';
import { AppIcon } from '@/components/app-icon';
import { Button, Loading } from '@/components/ui';
import { appForPath } from '@/lib/apps';
import { ADMIN, MODERATE, can, useSession } from '@/lib/session';

export default function StudioLayout({ children }: { children: React.ReactNode }) {
    const { me, signOut } = useSession();
    const router = useRouter();
    const pathname = usePathname();

    useEffect(() => {
        if (me === null) router.replace('/login');
    }, [me, router]);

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

    const launcher = pathname === '/';
    const app = appForPath(pathname);
    const profile = me.profiles.find((p) => p.id === me.active_profile_id) ?? me.profiles[0];

    return (
        <div className={`min-h-screen ${launcher ? 'wallpaper' : ''}`}>
            <header className={`sticky top-0 z-30 ${launcher ? '' : 'border-b border-line bg-panel/90 backdrop-blur-xl'}`}>
                <div className="mx-auto flex h-14 max-w-6xl items-center gap-2 px-4 sm:px-6">
                    <Link
                        href="/"
                        aria-label="Launcher"
                        title="Launcher"
                        aria-current={launcher ? 'page' : undefined}
                        className="tile rounded-lg outline-offset-2 focus-visible:outline-2 focus-visible:outline-accent"
                    >
                        <AppIcon name="home" size={32} className="transition-transform hover:scale-105" />
                    </Link>
                    {app && !launcher && (
                        <>
                            <span aria-hidden="true" className="text-muted">/</span>
                            <Link
                                href={app.href}
                                className="tile flex min-w-0 items-center gap-2 rounded-lg pr-1 outline-offset-2 focus-visible:outline-2 focus-visible:outline-accent"
                            >
                                <AppIcon name={app.icon} size={32} />
                                <span className="truncate text-base font-semibold">{app.title}</span>
                            </Link>
                        </>
                    )}
                    <div className="ml-auto">
                        <AccountMenu
                            name={profile?.display_name ?? me.account.email}
                            email={me.account.email}
                            onLauncher={launcher}
                            onSignOut={() => void signOut()}
                        />
                    </div>
                </div>
            </header>
            <main className="mx-auto max-w-6xl min-w-0 px-4 pt-4 pb-12 sm:px-6 lg:pt-8">{children}</main>
        </div>
    );
}

function AccountMenu({ name, email, onLauncher, onSignOut }: { name: string; email: string; onLauncher: boolean; onSignOut: () => void }) {
    const [open, setOpen] = useState(false);
    const root = useRef<HTMLDivElement>(null);
    const pathname = usePathname();

    useEffect(() => setOpen(false), [pathname]);
    useEffect(() => {
        if (!open) return;
        const close = (event: MouseEvent | KeyboardEvent) => {
            if (event instanceof KeyboardEvent ? event.key === 'Escape' : !root.current?.contains(event.target as Node)) setOpen(false);
        };
        document.addEventListener('mousedown', close);
        document.addEventListener('keydown', close);
        return () => {
            document.removeEventListener('mousedown', close);
            document.removeEventListener('keydown', close);
        };
    }, [open]);

    const initial = name.trim().charAt(0).toUpperCase() || '?';
    return (
        <div ref={root} className="relative">
            <button
                type="button"
                aria-haspopup="menu"
                aria-expanded={open}
                onClick={() => setOpen((o) => !o)}
                className={`flex items-center gap-2 rounded-full py-1 pr-3 pl-1 text-sm outline-offset-2 focus-visible:outline-2 focus-visible:outline-accent ${onLauncher ? 'bg-wall-glass text-wall-ink backdrop-blur-xl' : 'hover:bg-bg'}`}
            >
                <span aria-hidden="true" className="flex size-7 items-center justify-center rounded-full bg-accent text-xs font-semibold text-accent-ink">
                    {initial}
                </span>
                <span className="hidden max-w-40 truncate sm:inline">{name}</span>
            </button>
            {open && (
                <div role="menu" className="absolute right-0 mt-2 w-64 overflow-hidden rounded-xl border border-line bg-panel text-ink shadow-xl">
                    <div className="border-b border-line px-4 py-3">
                        <div className="truncate text-sm font-medium">{name}</div>
                        <div className="truncate text-xs text-muted">{email}</div>
                    </div>
                    <Link role="menuitem" href="/security" className="block px-4 py-2 text-sm hover:bg-bg">
                        Security
                    </Link>
                    <button role="menuitem" type="button" onClick={onSignOut} className="block w-full px-4 py-2 text-left text-sm hover:bg-bg">
                        Sign out
                    </button>
                </div>
            )}
        </div>
    );
}
