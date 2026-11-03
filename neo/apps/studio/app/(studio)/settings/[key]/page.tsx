'use client';

import { useParams } from 'next/navigation';
import { SettingsEditor } from '@/components/settings-editor';
import { Notice, PageHeader } from '@/components/ui';
import { SETTINGS_TITLES, humanize } from '@/lib/apps';
import { useSettingsData } from '@/lib/admin-data';

export default function SettingsSection() {
    const { key } = useParams<{ key: string }>();
    const { groups, replace } = useSettingsData();
    const group = groups?.find((g) => g.key === key);
    if (!group) return <Notice tone="error">There’s no settings group called {key}.</Notice>;
    return (
        <>
            <PageHeader title={SETTINGS_TITLES[key] ?? humanize(key)} description="Values that aren’t set use the module’s defaults. Changes reach every server without a restart." />
            <SettingsEditor group={group} onSaved={replace} />
        </>
    );
}
