'use client';

import { Monitor, Moon, Smartphone, Sun, Tablet, UserRound, UsersRound } from 'lucide-static';
import { useEffect, useRef, useState } from 'react';
import { api, summarize, type Schema } from '@/lib/api';
import { useSession } from '@/lib/session';
import { Glyph } from './glyph';
import { Notice } from './ui';

type PageInput = Schema<'PageInput'>;

/** The site, which draws the preview (NEO's /studio-preview). */
const SITE = process.env.NEXT_PUBLIC_SITE_URL;
const SITE_ORIGIN = (() => {
    try {
        return SITE ? new URL(SITE).origin : null;
    } catch {
        return null;
    }
})();

export const VIEWPORTS = {
    phone: { label: 'Phone', width: 390, icon: Smartphone },
    tablet: { label: 'Tablet', width: 820, icon: Tablet },
    desktop: { label: 'Desktop', width: 1280, icon: Monitor },
} as const;
export type Viewport = keyof typeof VIEWPORTS;

/**
 * A live preview of the page being edited: NEO draws it in a frame, sized
 * like a phone, tablet or desktop and scaled to fit, as a guest or as you,
 * light or dark. Each edit is resolved by una-rs without saving
 * (`POST /admin/layout/preview`) a moment after typing stops. Clicking a
 * block in the preview selects it here, and the selected block is outlined
 * there.
 */
export function PagePreview({ page, path, selected, onPick }: {
    page: PageInput;
    /** The path to show the page at; `null` when the page has segments and none is chosen. */
    path: string | null;
    /** The selected block's position in `page.blocks`. */
    selected: number | null;
    onPick: (index: number | null) => void;
}) {
    const { me } = useSession();
    const frame = useRef<HTMLIFrameElement>(null);
    const box = useRef<HTMLDivElement>(null);
    const [ready, setReady] = useState(false);
    const [viewport, setViewport] = useState<Viewport>('desktop');
    const [dark, setDark] = useState(false);
    const [asGuest, setAsGuest] = useState(false);
    const [error, setError] = useState<unknown>(null);
    const [loading, setLoading] = useState(false);
    const [boxWidth, setBoxWidth] = useState(0);
    const pick = useRef(onPick);
    pick.current = onPick;

    useEffect(() => {
        const onMessage = (event: MessageEvent) => {
            if (event.origin !== SITE_ORIGIN || event.source !== frame.current?.contentWindow) return;
            const message = event.data as { type?: string; block?: string | null };
            if (message?.type === 'una-rs:preview-ready') setReady(true);
            else if (message?.type === 'una-rs:preview-pick') pick.current(message.block ? Number(message.block) - 1 : null);
        };
        window.addEventListener('message', onMessage);
        return () => window.removeEventListener('message', onMessage);
    }, []);

    useEffect(() => {
        const el = box.current;
        if (!el) return;
        const observer = new ResizeObserver(([entry]) => setBoxWidth(entry?.contentRect.width ?? 0));
        observer.observe(el);
        return () => observer.disconnect();
    }, []);

    // Resolve the draft a moment after the last edit, and hand it to NEO.
    const draft = JSON.stringify(page);
    useEffect(() => {
        if (!ready || !SITE_ORIGIN) return;
        let live = true;
        const timer = setTimeout(async () => {
            setLoading(true);
            const result = await api.POST('/api/v1/admin/layout/preview', {
                body: { page: JSON.parse(draft) as PageInput, path: path ?? undefined, as_guest: asGuest, platform: 'web' },
            });
            if (!live) return;
            setLoading(false);
            if (result.error) {
                setError(result.error);
                return;
            }
            if (!result.data) return;
            setError(null);
            frame.current?.contentWindow?.postMessage(
                {
                    type: 'una-rs:preview',
                    page: result.data,
                    path: path ?? JSON.parse(draft).uri,
                    theme: dark ? 'dark' : 'light',
                    me: asGuest ? null : me,
                },
                SITE_ORIGIN,
            );
        }, 350);
        return () => {
            live = false;
            clearTimeout(timer);
        };
    }, [ready, draft, path, asGuest, dark, me]);

    useEffect(() => {
        if (!ready || !SITE_ORIGIN) return;
        frame.current?.contentWindow?.postMessage({ type: 'una-rs:preview-select', block: selected == null ? null : String(selected + 1) }, SITE_ORIGIN);
    }, [ready, selected]);

    if (!SITE_ORIGIN) {
        return <Notice tone="info">Set NEXT_PUBLIC_SITE_URL to NEO’s address to preview pages here.</Notice>;
    }

    const { width } = VIEWPORTS[viewport];
    const scale = boxWidth ? Math.min(1, boxWidth / width) : 1;
    const segment = (on: boolean) =>
        `flex h-7 items-center gap-1.5 rounded-full px-3 text-sm font-medium transition-colors duration-150 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent ${
            on ? 'bg-white text-gray-900 smooth-shadow-xs dark:bg-white/10 dark:text-white' : 'text-gray-600 hover:text-gray-900 dark:text-gray-300 dark:hover:text-white'
        }`;

    return (
        <div className="flex h-full flex-col gap-3">
            <div className="flex flex-wrap items-center gap-2">
                <div role="radiogroup" aria-label="Screen size" className="inline-flex rounded-full bg-black/5 p-0.5 dark:bg-white/5">
                    {(Object.keys(VIEWPORTS) as Viewport[]).map((v) => (
                        <button key={v} type="button" role="radio" aria-checked={viewport === v} onClick={() => setViewport(v)} className={segment(viewport === v)}>
                            <Glyph svg={VIEWPORTS[v].icon} className="size-4" />
                            <span className="sr-only sm:not-sr-only">{VIEWPORTS[v].label}</span>
                        </button>
                    ))}
                </div>
                <div role="radiogroup" aria-label="Viewer" className="inline-flex rounded-full bg-black/5 p-0.5 dark:bg-white/5">
                    <button type="button" role="radio" aria-checked={!asGuest} onClick={() => setAsGuest(false)} className={segment(!asGuest)} title="As you, signed in">
                        <Glyph svg={UserRound} className="size-4" /> <span className="sr-only sm:not-sr-only">You</span>
                    </button>
                    <button type="button" role="radio" aria-checked={asGuest} onClick={() => setAsGuest(true)} className={segment(asGuest)} title="As a guest">
                        <Glyph svg={UsersRound} className="size-4" /> <span className="sr-only sm:not-sr-only">Guest</span>
                    </button>
                </div>
                <div role="radiogroup" aria-label="Scheme" className="inline-flex rounded-full bg-black/5 p-0.5 dark:bg-white/5">
                    <button type="button" role="radio" aria-checked={!dark} aria-label="Light" title="Light" onClick={() => setDark(false)} className={segment(!dark)}>
                        <Glyph svg={Sun} className="size-4" />
                    </button>
                    <button type="button" role="radio" aria-checked={dark} aria-label="Dark" title="Dark" onClick={() => setDark(true)} className={segment(dark)}>
                        <Glyph svg={Moon} className="size-4" />
                    </button>
                </div>
                <span className="ml-auto text-xs text-muted" aria-live="polite">
                    {loading ? 'Updating…' : `${width}px${scale < 1 ? ` at ${Math.round(scale * 100)}%` : ''}`}
                </span>
            </div>
            {error ? <Notice tone="error">{summarize(error)}</Notice> : null}
            <div ref={box} className="relative min-h-[32rem] flex-1 overflow-hidden rounded-2xl bg-white ring-1 ring-black/10 dark:bg-black dark:ring-white/10">
                <iframe
                    ref={frame}
                    title="Page preview"
                    src={`${SITE}/studio-preview`}
                    className="absolute top-0 left-0 border-0"
                    style={{
                        width,
                        height: `${100 / scale}%`,
                        transform: `scale(${scale})`,
                        transformOrigin: 'top left',
                        left: scale === 1 && boxWidth > width ? (boxWidth - width) / 2 : 0,
                    }}
                />
            </div>
        </div>
    );
}
