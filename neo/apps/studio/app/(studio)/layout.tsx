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
                <TopBar />
                <main className="min-w-0 px-3 pt-[5.75rem] pb-3">{children}</main>
            </div>
        </LauncherProvider>
    );
}
