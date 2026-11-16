'use client';

import { AppWindowMac, PanelTop, SquareSquare, TabletSmartphone, TextCursorInput, Volleyball } from 'lucide-static';
import { usePathname } from 'next/navigation';
import { AppFrame } from '@/components/app-frame';
import { LoadError } from '@/components/load-error';
import { Loading } from '@/components/ui';
import { SettingsProvider, useSettingsData } from '@/lib/admin-data';

/** The Designer's sections, in UNA's order: how the site looks to guests. */
const SECTIONS = [
    { id: 'logo', title: 'Logo', icon: Volleyball, href: '/designer/logo' },
    { id: 'icon', title: 'Icon', icon: SquareSquare, href: '/designer/icon' },
    { id: 'cover', title: 'Cover', icon: PanelTop, href: '/designer/cover' },
    { id: 'splash', title: 'Splash', icon: AppWindowMac, href: '/designer/splash' },
    { id: 'app', title: 'App', icon: TabletSmartphone, href: '/designer/app' },
    { id: 'forms', title: 'Forms', icon: TextCursorInput, href: '/designer/forms' },
];

export default function DesignerLayout({ children }: { children: React.ReactNode }) {
    return (
        <SettingsProvider>
            <DesignerShell>{children}</DesignerShell>
        </SettingsProvider>
    );
}

function DesignerShell({ children }: { children: React.ReactNode }) {
    const { error, loading, groups } = useSettingsData();
    const pathname = usePathname();
    if (error) return <LoadError error={error} />;
    if (loading && !groups) return <Loading />;
    const current = SECTIONS.find((s) => pathname.startsWith(s.href))?.id;
    return (
        <AppFrame label="Designer sections" sections={SECTIONS} current={current}>
            {children}
        </AppFrame>
    );
}
