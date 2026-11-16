'use client';

import { SettingsEditor } from '@/components/settings-editor';
import { Notice, PageHeader } from '@/components/ui';
import { useSettingsData } from '@/lib/admin-data';

/** How forms label their fields, on the site and in the apps (UNA's Designer > Settings). */
export default function FormsSection() {
    const { groups, replace } = useSettingsData();
    const group = groups?.find((g) => g.key === 'forms');
    if (!group) return <Notice tone="error">The forms settings aren’t available.</Notice>;
    return (
        <>
            <PageHeader
                title="Forms"
                description="Labels above the fields (regular), or inside them, moving to the top once there is a value (adaptive). A form can have a style of its own, by its name, such as identity.login."
            />
            <SettingsEditor group={group} onSaved={replace} />
        </>
    );
}
