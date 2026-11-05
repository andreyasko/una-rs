'use client';

import { BrandingSlot } from '@/components/branding-slot';
import { LoadError } from '@/components/load-error';
import { Loading, PageHeader } from '@/components/ui';
import { useBranding } from '@/lib/branding';

export default function IconSection() {
    const { branding, setBranding, error } = useBranding();
    if (error) return <LoadError error={error} />;
    if (!branding) return <Loading />;
    return (
        <>
            <PageHeader title="Icon" description="The site’s icon in browser tabs, bookmarks and on home screens." />
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <BrandingSlot slot="icon" title="Icon" hint="A square PNG, at least 512 by 512 pixels." branding={branding} onChange={setBranding} />
            </div>
        </>
    );
}
