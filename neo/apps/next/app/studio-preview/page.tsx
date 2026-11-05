'use client';

/**
 * Studio's live page preview: Studio frames this page and posts it the page
 * being edited, as una-rs resolved it (`POST /admin/layout/preview`); this
 * page draws it with NEO's own layouts and blocks, so it looks as it will.
 * Blocks with nothing to show get samples (`lib/una-rs/samples.ts`).
 *
 * Only Studio's origin may frame it (next.config.js) or talk to it. A click
 * selects the block under it in Studio instead of following links.
 */
import { useEffect, useRef, useState } from 'react';
import Root from 'app/root-client';
import { queryClient } from 'app/lib/platform/query-client';
import { useLayoutSettingsStore } from 'app/context/layout-settings';
import { catalog } from 'app/lib/una-rs/i18n';
import { pageData, toUser } from 'app/lib/una-rs/page';
import { withSamples } from 'app/lib/una-rs/samples';
import type { Schema } from 'app/lib/una-rs/client';

type Message =
    | {
          type: 'una-rs:preview';
          page: Schema<'ResolvedPage'>;
          /** The path the page is shown at (`/`, `/posts/123`). */
          path: string;
          theme: 'light' | 'dark';
          /** The viewer to draw it for; absent for a guest. */
          me?: Schema<'Me'> | null;
          locale?: string;
      }
    | { type: 'una-rs:preview-select'; block: string | null };

const STUDIO = (() => {
    try {
        return process.env.NEXT_PUBLIC_STUDIO_URL ? new URL(process.env.NEXT_PUBLIC_STUDIO_URL).origin : null;
    } catch {
        return null;
    }
})();

type Shown = { data: ReturnType<typeof pageData>; path: string; version: number };

export default function StudioPreview() {
    const [shown, setShown] = useState<Shown | null>(null);
    const version = useRef(0);

    useEffect(() => {
        if (!STUDIO || window.parent === window) return;
        const post = (message: object) => window.parent.postMessage(message, STUDIO);

        const onMessage = async (event: MessageEvent) => {
            if (event.origin !== STUDIO || event.source !== window.parent) return;
            const message = event.data as Message;
            if (message?.type === 'una-rs:preview') {
                // The scheme for this preview only: not saved to the viewer's settings.
                const settings = useLayoutSettingsStore.getState().layoutSettings ?? {};
                useLayoutSettingsStore.setState({ layoutSettings: { ...settings, theme: message.theme } });
                const messages = await catalog(message.locale ?? 'en');
                // Last edit's lists, not an older page's: start from an empty cache.
                queryClient.clear();
                const user = message.me ? toUser(message.me) : undefined;
                const data = pageData(withSamples(message.page), message.path, messages, user);
                version.current += 1;
                setShown({ data, path: message.path, version: version.current });
            } else if (message?.type === 'una-rs:preview-select') {
                document.querySelectorAll('[data-rs-block]').forEach((el) => {
                    const on = (el as HTMLElement).dataset.rsBlock === message.block;
                    (el as HTMLElement).style.outline = on ? '2px solid #3b82f6' : '';
                    (el as HTMLElement).style.outlineOffset = on ? '4px' : '';
                    (el as HTMLElement).style.borderRadius = on ? '16px' : '';
                    if (on) el.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
                });
            }
        };

        // A click selects its block in Studio; nothing in the preview navigates.
        const onClick = (event: MouseEvent) => {
            const target = event.target as HTMLElement | null;
            const block = target?.closest<HTMLElement>('[data-rs-block]');
            if (target?.closest('a, button, [role=link], [role=button]')) event.preventDefault();
            post({ type: 'una-rs:preview-pick', block: block?.dataset.rsBlock ?? null });
        };

        window.addEventListener('message', onMessage);
        document.addEventListener('click', onClick, true);
        post({ type: 'una-rs:preview-ready' });
        return () => {
            window.removeEventListener('message', onMessage);
            document.removeEventListener('click', onClick, true);
        };
    }, []);

    if (!STUDIO) return <p style={{ padding: 24, fontFamily: 'system-ui' }}>Set NEXT_PUBLIC_STUDIO_URL to preview pages from Studio.</p>;
    if (!shown) return null;
    return <Root key={shown.version} path={shown.path.replace(/^\//, '')} data={shown.data} uri={shown.data.uri} url={shown.data.url} code={200} />;
}
