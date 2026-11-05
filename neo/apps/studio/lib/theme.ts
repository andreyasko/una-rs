'use client';

import { useEffect, useState } from 'react';

export type Theme = 'auto' | 'light' | 'dark';

const KEY = 'studio.theme';

function read(): Theme {
    try {
        const value = localStorage.getItem(KEY);
        return value === 'light' || value === 'dark' ? value : 'auto';
    } catch {
        return 'auto';
    }
}

const SYSTEM_DARK = '(prefers-color-scheme: dark)';

/** Sets the scheme on the page; Auto takes the system's, now. */
function apply(theme: Theme) {
    const dark = theme === 'dark' || (theme === 'auto' && window.matchMedia(SYSTEM_DARK).matches);
    document.documentElement.setAttribute('data-theme', dark ? 'dark' : 'light');
}

/** The viewer's theme, kept in this browser; Auto follows the system. */
export function useTheme(): [Theme, (theme: Theme) => void] {
    // Studio draws its chrome only in the browser, once the session is known.
    const [theme, setTheme] = useState<Theme>(read);
    const choose = (next: Theme) => {
        setTheme(next);
        apply(next);
        try {
            if (next === 'auto') localStorage.removeItem(KEY);
            else localStorage.setItem(KEY, next);
        } catch {
            // Without storage the choice lasts until the page reloads.
        }
    };
    return [theme, choose];
}

/** Applies the saved theme, and follows the system's while it's Auto. */
export function ThemeOnLoad() {
    useEffect(() => {
        apply(read());
        const system = window.matchMedia(SYSTEM_DARK);
        const follow = () => {
            if (read() === 'auto') apply('auto');
        };
        system.addEventListener('change', follow);
        return () => system.removeEventListener('change', follow);
    }, []);
    return null;
}
