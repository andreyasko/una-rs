'use client';

import { SettingsEditor } from '@/components/settings-editor';
import { Notice, PageHeader } from '@/components/ui';
import { useSettingsData } from '@/lib/admin-data';

/** What guests see instead of the home page, on the web and in the apps. */
export default function SplashSection() {
    const { groups, replace } = useSettingsData();
    const group = groups?.find((g) => g.key === 'splash');
    if (!group) return <Notice tone="error">The splash settings aren’t available.</Notice>;
    return (
        <>
            <PageHeader
                title="Splash"
                description="Guests opening the home page see this instead: a title and slogan, a picture, the sign-in form and a link to sign up. Each platform has its own switch."
            />
            <SettingsEditor group={group} onSaved={replace} />
        </>
    );
}
