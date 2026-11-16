'use client';

import { Building2, List, UserRound } from 'lucide-static';
import { usePathname } from 'next/navigation';
import { AppFrame } from '@/components/app-frame';

/** The Forms app's sections: each kind of profile's fields, then the lists they draw from. */
const SECTIONS = [
    { id: 'person', title: 'People', icon: UserRound, href: '/forms/person' },
    { id: 'organization', title: 'Organizations', icon: Building2, href: '/forms/organization' },
    { id: 'lists', title: 'Lists', icon: List, href: '/forms/lists' },
];

export default function FormsLayout({ children }: { children: React.ReactNode }) {
    const pathname = usePathname();
    const current = SECTIONS.find((s) => pathname === s.href || pathname.startsWith(`${s.href}/`))?.id;
    return (
        <AppFrame label="Forms sections" sections={SECTIONS} current={current}>
            {children}
        </AppFrame>
    );
}
