'use client';

import { useEffect, useRef } from 'react';

/**
 * Opens a `<dialog>` as a modal while it's mounted (and `open`): the browser
 * makes the rest of the page inert and closes it on Escape (handle `onCancel`).
 * When it goes away, focus returns to whatever had it before.
 */
export function useModal(open = true) {
    const ref = useRef<HTMLDialogElement>(null);
    useEffect(() => {
        const dialog = ref.current;
        if (!open || !dialog) return;
        const before = document.activeElement instanceof HTMLElement ? document.activeElement : null;
        if (!dialog.open) dialog.showModal();
        return () => {
            if (dialog.open) dialog.close();
            before?.focus();
        };
    }, [open]);
    return ref;
}
