// The browser's address on the web: a chip replaces the history entry and keeps the scroll. See list-address.ts.
import { usePathname, useRouter, useSearchParams } from 'next/navigation';
import type { ListAddress } from './list-address.types';

export function useListAddress(): ListAddress {
    const path = usePathname() ?? '/';
    const params = useSearchParams();
    const router = useRouter();
    return {
        path,
        search: new URLSearchParams(params?.toString() ?? ''),
        go: (href: string) => router.replace(href, { scroll: false }),
    };
}
