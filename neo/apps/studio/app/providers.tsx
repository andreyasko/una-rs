'use client';

import { ConfirmProvider } from '@/lib/confirm';
import { SessionProvider } from '@/lib/session';

export function Providers({ children }: { children: React.ReactNode }) {
    return (
        <SessionProvider>
            <ConfirmProvider>{children}</ConfirmProvider>
        </SessionProvider>
    );
}
