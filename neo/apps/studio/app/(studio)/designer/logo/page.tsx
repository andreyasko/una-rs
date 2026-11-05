'use client';

import { BrandingSlot } from '@/components/branding-slot';
import { LoadError } from '@/components/load-error';
import { Loading, PageHeader } from '@/components/ui';
import { useBranding } from '@/lib/branding';

/** The logo and the mark, each for light and dark schemes, as UNA's Designer sets them. */
export default function LogoSection() {
    const { branding, setBranding, error } = useBranding();
    if (error) return <LoadError error={error} />;
    if (!branding) return <Loading />;
    const slot = (slot: 'logo' | 'logo_dark' | 'mark' | 'mark_dark', title: string, hint: string) => (
        <BrandingSlot slot={slot} title={title} hint={hint} branding={branding} onChange={setBranding} />
    );
    return (
        <>
            <PageHeader title="Logo" description="The logo shows in the header on wider screens; the mark, a short square logo, where there’s little room. Without one, NEO shows its own." />
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                {slot('logo', 'Logo', 'For light schemes. A wide PNG or WebP with a transparent background.')}
                {slot('logo_dark', 'Logo, dark', 'For dark schemes; the light one is used when empty.')}
                {slot('mark', 'Mark', 'A square logo, for light schemes.')}
                {slot('mark_dark', 'Mark, dark', 'For dark schemes; the light one is used when empty.')}
            </div>
        </>
    );
}
