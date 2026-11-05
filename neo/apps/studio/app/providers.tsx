'use client';

import { ConfirmProvider } from '@/lib/confirm';
import { SessionProvider } from '@/lib/session';
import { ThemeOnLoad } from '@/lib/theme';

export function Providers({ children }: { children: React.ReactNode }) {
    return (
        <SessionProvider>
            <ThemeOnLoad />
            <ConfirmProvider>{children}</ConfirmProvider>
        </SessionProvider>
    );
}
