import type { Metadata } from 'next';
import { headers } from 'next/headers';
import { Providers } from './providers';
import './globals.css';

export const metadata: Metadata = {
    title: 'Studio',
    robots: { index: false, follow: false },
};

export default async function RootLayout({ children }: { children: React.ReactNode }) {
    // Reading the request makes every page dynamic, so each gets its own CSP nonce.
    await headers();
    return (
        <html lang="en">
            <body className="min-h-screen antialiased">
                <Providers>{children}</Providers>
            </body>
        </html>
    );
}
