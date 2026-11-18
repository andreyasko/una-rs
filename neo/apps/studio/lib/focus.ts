'use client';

import { useCallback, useEffect, useRef, useState } from 'react';

/** How long a place to focus is waited for before it is given up. */
const WAIT_MS = 4000;

/**
 * Moves focus to where work goes on after the control that had it went
 * away or was switched off: a row that was deleted, a form that closed, a
 * button that is off while a change is saved. Call the function it returns
 * with element ids in order of preference; the first that is drawn and can
 * take focus gets it, once it can.
 */
export function useFocusOn(): (...ids: string[]) => void {
    const wanted = useRef<{ ids: string[]; since: number } | null>(null);
    // Asking draws once more, so the look below happens even if nothing else changed.
    const [, draw] = useState(0);
    // After every draw: what is waited for may only now be there, or enabled.
    useEffect(() => {
        const want = wanted.current;
        if (!want) return;
        if (Date.now() - want.since > WAIT_MS) {
            wanted.current = null;
            return;
        }
        for (const id of want.ids) {
            const element = document.getElementById(id);
            if (!element || element.matches(':disabled')) continue;
            element.focus();
            wanted.current = null;
            return;
        }
    });
    return useCallback((...ids: string[]) => {
        wanted.current = { ids, since: Date.now() };
        draw((n) => n + 1);
    }, []);
}
