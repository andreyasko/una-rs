'use client';

import { usePathname, useRouter } from 'next/navigation';
import { useEffect } from 'react';
import { TopBar } from '@/components/top-bar';
import { Button, Loading } from '@/components/ui';
import { LauncherProvider } from '@/lib/launcher';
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
    return (
        <LauncherProvider>
            {/* UNA's frame: flat gray-100 (launcher) or gray-200 (apps), a 12px gutter, no max width. */}
            <div className={`min-h-screen ${launcher ? 'bg-[var(--bg-launcher)]' : 'bg-bg'}`}>
                <a
                    href="#content"
                    className="plate sr-only rounded-lg px-3 py-2 text-sm font-medium focus:not-sr-only focus:fixed focus:top-3 focus:left-3 focus:z-50 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
                >
                    Skip to content
                </a>
                <TopBar />
                <main id="content" tabIndex={-1} className="min-w-0 px-3 pt-[5.75rem] pb-3 focus:outline-none">
                    {children}
                </main>
            </div>
        </LauncherProvider>
    );
}
