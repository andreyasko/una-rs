'use client';

import { usePathname, useRouter } from 'next/navigation';
import { useEffect } from 'react';
import { TopBar } from '@/components/top-bar';
import { Button, Loading } from '@/components/ui';
import { LauncherProvider } from '@/lib/launcher';
import { appForPath } from '@/lib/apps';
import { ANY_STUDIO, ASSIGN_ROLES, MODERATE, can, useSession } from '@/lib/session';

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

    // Studio opens to accounts with a Studio role, to moderators for their
    // queue, and to those who give member roles for the accounts app (the
    // frame's routes name the same).
    if (!can(me, [ANY_STUDIO, MODERATE, ASSIGN_ROLES])) {
        return (
            <main className="mx-auto max-w-md space-y-4 p-8">
                <h1 className="text-lg font-semibold">No access</h1>
                <p className="text-sm text-muted">This account has no part of Studio and can’t moderate the site. Sign in with another account.</p>
                <Button onClick={() => void signOut()}>Sign out</Button>
            </main>
        );
    }

    const launcher = pathname === '/';
    // An app the viewer's Studio roles don't open, reached by its address.
    const app = appForPath(pathname);
    const closed = app?.needs != null && !can(me, app.needs);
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
                    {closed ? (
                        <div className="mx-auto max-w-md space-y-2 p-8">
                            <h1 className="text-lg font-semibold">No access to {app.title}</h1>
                            <p className="text-sm text-muted">Your Studio roles don’t include this part of Studio. An owner can give you a role that does.</p>
                        </div>
                    ) : (
                        children
                    )}
                </main>
            </div>
        </LauncherProvider>
    );
}
