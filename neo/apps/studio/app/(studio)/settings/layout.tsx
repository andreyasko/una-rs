'use client';

import { Bell, Cpu, Globe, Heart, Image, LayoutGrid, Link2, Rss, Search, Settings2, ShieldAlert, ShieldCheck, UserRound, UserRoundKey } from 'lucide-static';
import { usePathname } from 'next/navigation';
import { AppFrame } from '@/components/app-frame';
import { LoadError } from '@/components/load-error';
import { Loading } from '@/components/ui';
import { SETTINGS_TITLES, bySettingsOrder, humanize } from '@/lib/apps';
import { SettingsProvider, isCoreGroup, useSettingsData } from '@/lib/admin-data';
import { STUDIO, can, useSession } from '@/lib/session';

export default function SettingsLayout({ children }: { children: React.ReactNode }) {
    return (
        <SettingsProvider>
            <SettingsShell>{children}</SettingsShell>
        </SettingsProvider>
    );
}

function SettingsShell({ children }: { children: React.ReactNode }) {
    const { groups, modules, error, loading } = useSettingsData();
    const { me } = useSession();
    const pathname = usePathname();
    if (error) return <LoadError error={error} />;
    if (loading && !groups) return <Loading />;

    const core = (groups ?? []).filter((g) => isCoreGroup(g, modules)).sort(bySettingsOrder);
    const sections = core.map((group) => ({
        id: group.key,
        title: SETTINGS_TITLES[group.key] ?? humanize(group.key),
        icon: GROUP_ICONS[group.key] ?? Settings2,
        href: `/settings/${encodeURIComponent(group.key)}`,
    }));
    // Not a settings group: each kind of notification's defaults per channel,
    // which are Studio's extensions part.
    if (can(me, STUDIO.extensions)) sections.push({ id: 'notifications', title: 'Notifications', icon: Bell, href: '/settings/notifications' });
    const current = sections.find((s) => pathname === s.href)?.id;
    return (
        <AppFrame label="Settings sections" sections={sections} current={current}>
            {children}
        </AppFrame>
    );
}

/** Each core settings group's glyph. */
const GROUP_ICONS: Record<string, string> = {
    site: Globe,
    identity: UserRound,
    admin: ShieldCheck,
    roles: UserRoundKey,
    social: Heart,
    spam: ShieldAlert,
    link_previews: Link2,
    media: Image,
    kernel: Cpu,
    search: Search,
    notify: Bell,
    timeline: Rss,
    layout: LayoutGrid,
};
