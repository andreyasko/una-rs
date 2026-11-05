import type { Metadata } from 'next';
import { headers } from 'next/headers';
import { Providers } from './providers';
import './globals.css';

export const metadata: Metadata = {
    title: 'Studio',
    robots: { index: false, follow: false },
};

/**
 * Sets the saved theme before the first paint, so a dark page doesn't flash
 * light. Mirrors `apply()` in lib/theme.ts (key `studio.theme`).
 */
const THEME_BEFORE_PAINT =
    "try{var t=localStorage.getItem('studio.theme');var d=t==='dark'||(t!=='light'&&matchMedia('(prefers-color-scheme: dark)').matches);document.documentElement.setAttribute('data-theme',d?'dark':'light')}catch(e){}";

export default async function RootLayout({ children }: { children: React.ReactNode }) {
    // Reading the request makes every page dynamic, so each gets its own CSP nonce.
    const nonce = (await headers()).get('x-nonce') ?? undefined;
    return (
        // The script above sets data-theme before React hydrates.
        <html lang="en" suppressHydrationWarning>
            <head>
                <script nonce={nonce} dangerouslySetInnerHTML={{ __html: THEME_BEFORE_PAINT }} />
            </head>
            <body className="min-h-screen antialiased">
                <Providers>{children}</Providers>
            </body>
        </html>
    );
}
