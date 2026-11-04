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

function apply(theme: Theme) {
    if (theme === 'auto') document.documentElement.removeAttribute('data-theme');
    else document.documentElement.setAttribute('data-theme', theme);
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

/** Applies the saved theme once, before the account menu is opened. */
export function ThemeOnLoad() {
    useEffect(() => apply(read()), []);
    return null;
}
