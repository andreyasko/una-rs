'use client';

import { BrandingSlot } from '@/components/branding-slot';
import { LoadError } from '@/components/load-error';
import { Loading, PageHeader } from '@/components/ui';
import { useBranding } from '@/lib/branding';

export default function CoverSection() {
    const { branding, setBranding, error } = useBranding();
    if (error) return <LoadError error={error} />;
    if (!branding) return <Loading />;
    return (
        <>
            <PageHeader title="Cover" description="The cover profiles show until they choose their own." />
            <BrandingSlot slot="cover" title="Default cover" hint="A wide image, about 1600 by 600 pixels." branding={branding} onChange={setBranding} cover />
        </>
    );
}
