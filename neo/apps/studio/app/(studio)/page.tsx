'use client';

import Link from 'next/link';
import { Card, Notice, PageHeader, TextLink } from '@/components/ui';
import { api } from '@/lib/api';
import { ADMIN, MODERATE, can, useSession } from '@/lib/session';
import { useLoad } from '@/lib/use-load';

const SECTIONS = [
    { href: '/settings', title: 'Settings', text: 'Each module’s typed settings.', needs: ADMIN },
    { href: '/modules', title: 'Modules', text: 'Turn optional modules on and off.', needs: ADMIN },
    { href: '/permissions', title: 'Permissions', text: 'What each role may do, and quotas.', needs: ADMIN },
    { href: '/pages', title: 'Pages', text: 'Server-driven pages and their blocks.', needs: ADMIN },
    { href: '/menus', title: 'Menus', text: 'Site navigation.', needs: ADMIN },
    { href: '/moderation', title: 'Moderation', text: 'Reports and items waiting for approval.', needs: MODERATE },
    { href: '/audit', title: 'Audit log', text: 'Every administrative change.', needs: ADMIN },
];

type Counted = { items: unknown[]; next_cursor?: string | null };

export default function Overview() {
    const { me } = useSession();
    const moderator = can(me, MODERATE);
    const reports = useLoad<Counted>(() => (moderator ? api.GET('/api/v1/moderation/reports', { params: { query: { limit: 50 } } }) : Promise.resolve({})), [moderator]);
    const pending = useLoad<Counted>(() => (moderator ? api.GET('/api/v1/moderation/pending', { params: { query: { limit: 50 } } }) : Promise.resolve({})), [moderator]);

    const count = (page?: Counted) =>
        page ? `${page.items.length}${page.next_cursor ? '+' : ''}` : '–';

    return (
        <>
            <PageHeader title="Overview" />
            {can(me, ADMIN) && !me?.account.two_factor && (
                <div className="mb-6">
                    <Notice tone="error">
                        Two-factor authentication is off for this account, and administration needs it. <TextLink href="/security">Turn it on</TextLink>.
                    </Notice>
                </div>
            )}
            {moderator && (
                <div className="mb-6 grid gap-3 sm:grid-cols-2">
                    <Card>
                        <div className="text-sm text-muted">Open reports</div>
                        <div className="mt-1 text-2xl font-semibold tabular-nums">{count(reports.data)}</div>
                    </Card>
                    <Card>
                        <div className="text-sm text-muted">Waiting for approval</div>
                        <div className="mt-1 text-2xl font-semibold tabular-nums">{count(pending.data)}</div>
                    </Card>
                </div>
            )}
            <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
                {SECTIONS.filter((s) => can(me, s.needs)).map((section) => (
                    <Link key={section.href} href={section.href} className="rounded-lg border border-line bg-panel p-4 hover:border-accent">
                        <div className="font-medium">{section.title}</div>
                        <div className="mt-1 text-sm text-muted">{section.text}</div>
                    </Link>
                ))}
            </div>
        </>
    );
}
