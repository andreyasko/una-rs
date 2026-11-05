'use client';

import { SettingsEditor } from '@/components/settings-editor';
import { Notice, PageHeader } from '@/components/ui';
import { useSettingsData } from '@/lib/admin-data';

/** The installed app's name and colours (UNA's PWA section), and the logo's text. */
export default function AppSection() {
    const { groups, replace } = useSettingsData();
    const group = groups?.find((g) => g.key === 'branding');
    if (!group) return <Notice tone="error">The branding settings aren’t available.</Notice>;
    return (
        <>
            <PageHeader title="App" description="How the site looks installed on a phone or desktop: its name and colours. Empty names use the site’s name." />
            <SettingsEditor group={group} onSaved={replace} />
        </>
    );
}
