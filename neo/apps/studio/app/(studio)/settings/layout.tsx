'use client';

import Link from 'next/link';
import { usePathname } from 'next/navigation';
import { LoadError } from '@/components/load-error';
import { Loading } from '@/components/ui';
import { SETTINGS_TITLES, bySettingsOrder, humanize, moduleLook } from '@/lib/apps';
import { SettingsProvider, isCoreGroup, useSettingsData } from '@/lib/admin-data';

export default function SettingsLayout({ children }: { children: React.ReactNode }) {
    return (
        <SettingsProvider>
            <SettingsShell>{children}</SettingsShell>
        </SettingsProvider>
    );
}

function SettingsShell({ children }: { children: React.ReactNode }) {
    const { groups, modules, error, loading } = useSettingsData();
    const pathname = usePathname();
    if (error) return <LoadError error={error} />;
    if (loading && !groups) return <Loading />;

    const core = (groups ?? []).filter((g) => isCoreGroup(g, modules)).sort(bySettingsOrder);
    const elsewhere = (groups ?? []).filter((g) => !isCoreGroup(g, modules));

    return (
        <div className="lg:grid lg:grid-cols-[13rem_1fr] lg:gap-8">
            <nav aria-label="Settings sections" className="mb-6 lg:mb-0">
                <ul className="flex gap-1 overflow-x-auto pb-1 lg:flex-col lg:overflow-visible">
                    {core.map((group) => {
                        const href = `/settings/${encodeURIComponent(group.key)}`;
                        const active = pathname === href;
                        return (
                            <li key={group.key} className="shrink-0">
                                <Link
                                    href={href}
                                    aria-current={active ? 'page' : undefined}
                                    className={`block rounded-md px-3 py-1.5 text-sm whitespace-nowrap ${active ? 'bg-panel font-medium text-ink shadow-sm ring-1 ring-line' : 'text-muted hover:bg-panel hover:text-ink'}`}
                                >
                                    {SETTINGS_TITLES[group.key] ?? humanize(group.key)}
                                </Link>
                            </li>
                        );
                    })}
                </ul>
                {elsewhere.length > 0 && (
                    <div className="mt-6 hidden lg:block">
                        <div className="px-3 pb-1 text-xs font-medium text-muted">In their apps</div>
                        <ul>
                            {elsewhere.map((group) => (
                                <li key={group.key}>
                                    <Link href={`/apps/${encodeURIComponent(group.module)}`} className="block rounded-md px-3 py-1.5 text-sm text-muted hover:bg-panel hover:text-ink">
                                        {moduleLook(group.module).title}
                                    </Link>
                                </li>
                            ))}
                        </ul>
                    </div>
                )}
            </nav>
            <div className="min-w-0">{children}</div>
        </div>
    );
}
