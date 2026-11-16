'use client';

import { useRouter } from 'next/navigation';
import { useEffect } from 'react';
import { Loading } from '@/components/ui';

/** Opens people's fields. */
export default function FormsIndex() {
    const router = useRouter();
    useEffect(() => {
        router.replace('/forms/person');
    }, [router]);
    return <Loading />;
}
