'use client';

import { useRouter } from 'next/navigation';
import { useEffect } from 'react';
import { Loading } from '@/components/ui';
import { isCoreGroup, useSettingsData } from '@/lib/admin-data';
import { STUDIO, can, useSession } from '@/lib/session';

/** Opens the first section: a settings group, or the notifications' defaults for Studio's extensions part alone. */
export default function SettingsIndex() {
    const { groups, modules, loading } = useSettingsData();
    const { me } = useSession();
    const router = useRouter();
    const first = groups?.find((g) => g.key === 'site') ?? groups?.find((g) => isCoreGroup(g, modules));
    const href = first ? `/settings/${encodeURIComponent(first.key)}` : !loading && can(me, STUDIO.extensions) ? '/settings/notifications' : null;
    useEffect(() => {
        if (href) router.replace(href);
    }, [href, router]);
    return <Loading />;
}
