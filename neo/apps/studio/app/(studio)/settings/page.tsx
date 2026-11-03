'use client';

import { useRouter } from 'next/navigation';
import { useEffect } from 'react';
import { Loading } from '@/components/ui';
import { isCoreGroup, useSettingsData } from '@/lib/admin-data';

/** Opens the first section. */
export default function SettingsIndex() {
    const { groups, modules } = useSettingsData();
    const router = useRouter();
    const first = groups?.find((g) => g.key === 'site') ?? groups?.find((g) => isCoreGroup(g, modules));
    useEffect(() => {
        if (first) router.replace(`/settings/${encodeURIComponent(first.key)}`);
    }, [first, router]);
    return <Loading />;
}
