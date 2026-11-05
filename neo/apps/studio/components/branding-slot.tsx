'use client';

import { useRef, useState } from 'react';
import { api, summarize, type Schema } from '@/lib/api';
import { useConfirmed } from '@/lib/confirm';
import { Button, Notice } from './ui';

type Branding = Schema<'Branding'>;
export type Slot = 'logo' | 'logo_dark' | 'mark' | 'mark_dark' | 'icon' | 'cover';

function csrfToken(): string {
    const match = document.cookie.match(/(?:^|;\s*)una_csrf=([^;]*)/);
    return match?.[1] ? decodeURIComponent(match[1]) : '';
}

/** Uploads a file as the signed-in account and returns the upload's id. */
async function upload(file: File): Promise<string> {
    const body = new FormData();
    body.append('file', file);
    const response = await fetch('/api/v1/uploads', {
        method: 'POST',
        body,
        headers: { 'x-csrf-token': csrfToken() },
        credentials: 'same-origin',
    });
    const json = await response.json().catch(() => ({}));
    if (!response.ok) throw json;
    return json.id as string;
}

/**
 * One branding image, as UNA's Designer shows it: a card with the image on
 * a light and a dark stage, and buttons to replace or remove it.
 */
export function BrandingSlot({ slot, title, hint, branding, onChange, cover = false }: {
    slot: Slot;
    title: string;
    hint: string;
    branding: Branding;
    onChange: (branding: Branding) => void;
    /** Shown wide, as covers are. */
    cover?: boolean;
}) {
    const confirmed = useConfirmed();
    const input = useRef<HTMLInputElement>(null);
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState<unknown>(null);
    const src = (branding.images as Record<string, string | undefined>)[slot];

    const choose = async (file: File | undefined) => {
        if (!file) return;
        setBusy(true);
        setError(null);
        try {
            const media_id = await upload(file);
            const result = await confirmed(() =>
                api.PUT('/api/v1/admin/branding/{slot}', { params: { path: { slot } }, body: { media_id } }),
            );
            if (result.error) setError(result.error);
            else if (result.data) onChange(result.data);
        } catch (e) {
            setError(e);
        } finally {
            setBusy(false);
            if (input.current) input.current.value = '';
        }
    };

    const remove = async () => {
        setBusy(true);
        setError(null);
        const result = await confirmed(() => api.DELETE('/api/v1/admin/branding/{slot}', { params: { path: { slot } } }));
        setBusy(false);
        if (result.error) {
            setError(result.error);
            return;
        }
        onChange({ ...branding, images: Object.fromEntries(Object.entries(branding.images).filter(([k]) => k !== slot)) });
    };

    const stage = (dark: boolean) => (
        <div
            className={`flex items-center justify-center overflow-hidden ${cover ? 'aspect-[8/3]' : 'h-24'} ${dark ? 'bg-[#0a0a0c]' : 'bg-white'}`}
        >
            {src ? (
                // eslint-disable-next-line @next/next/no-img-element
                <img src={src} alt="" className={cover ? 'h-full w-full object-cover' : 'max-h-16 max-w-[80%] object-contain'} />
            ) : (
                <span className={`text-xs ${dark ? 'text-white/40' : 'text-black/40'}`}>NEO’s own</span>
            )}
        </div>
    );

    return (
        <div className="overflow-hidden rounded-xl bg-white ring-1 ring-black/10 dark:bg-white/5 dark:ring-white/10">
            <div className={`grid ${cover ? 'grid-cols-1' : 'grid-cols-2'}`}>
                {stage(false)}
                {!cover && stage(true)}
            </div>
            <div className="space-y-3 p-4">
                <div>
                    <div className="text-sm font-semibold">{title}</div>
                    <div className="text-xs text-muted">{hint}</div>
                </div>
                {error ? <Notice tone="error">{summarize(error)}</Notice> : null}
                <div className="flex gap-2">
                    <input
                        ref={input}
                        type="file"
                        accept="image/png,image/jpeg,image/gif,image/webp"
                        className="hidden"
                        onChange={(e) => void choose(e.target.files?.[0])}
                    />
                    <Button onClick={() => input.current?.click()} disabled={busy}>
                        {src ? 'Replace' : 'Upload'}
                    </Button>
                    {src && (
                        <Button onClick={() => void remove()} disabled={busy}>
                            Remove
                        </Button>
                    )}
                </div>
            </div>
        </div>
    );
}
