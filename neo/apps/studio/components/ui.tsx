'use client';

import Link from 'next/link';
import type { ButtonHTMLAttributes, InputHTMLAttributes, ReactNode, SelectHTMLAttributes, TextareaHTMLAttributes } from 'react';

type Tone = 'primary' | 'plain' | 'danger';

/**
 * UNA's buttons: gradient plates with a double hairline, 36px (44px with
 * `size="form"`), pressed to 95%. Primary is the neutral dark plate; UNA
 * has no danger button, so destructive ones are plain plates in red.
 */
export function Button({ tone = 'plain', size = 'regular', className = '', ...props }: ButtonHTMLAttributes<HTMLButtonElement> & {
    tone?: Tone;
    size?: 'regular' | 'form' | 'mini';
}) {
    const tones: Record<Tone, string> = {
        primary: 'plate plate-primary',
        plain: 'plate',
        danger: 'plate !text-danger',
    };
    const sizes = {
        regular: 'h-9 px-3 rounded-lg text-sm leading-5',
        form: 'h-11 px-4 rounded-xl text-base leading-6',
        mini: 'h-7 px-2.5 rounded-md text-xs',
    };
    return (
        <button
            {...props}
            className={`inline-flex items-center justify-center gap-2 font-medium whitespace-nowrap disabled:cursor-not-allowed focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-600 focus-visible:ring-offset-2 ${sizes[size]} ${tones[tone]} ${className}`}
        />
    );
}

/** UNA's fields: a black/5 fill with an inset ring and no border. */
const control = 'field w-full rounded-lg px-3 h-9 text-sm font-medium';

export function Input(props: InputHTMLAttributes<HTMLInputElement>) {
    return <input {...props} className={`${control} ${props.className ?? ''}`} />;
}

export function Textarea(props: TextareaHTMLAttributes<HTMLTextAreaElement>) {
    return <textarea {...props} className={`field w-full rounded-lg px-3 py-2 font-mono text-xs ${props.className ?? ''}`} />;
}

export function Select(props: SelectHTMLAttributes<HTMLSelectElement>) {
    return <select {...props} className={`${control} ${props.className ?? ''}`} />;
}

/** A caption above its field, help below in 12px gray; errors in red. */
export function Field({ label, hint, error, children }: { label: string; hint?: string; error?: string; children: ReactNode }) {
    return (
        <label className="block space-y-[5px]">
            <span className="text-sm text-gray-700 dark:text-gray-300">{label}</span>
            {children}
            {hint && !error && <span className="mt-1 block text-xs text-gray-600 dark:text-gray-400">{hint}</span>}
            {error && <span className="mt-1 block text-xs italic text-danger">{error}</span>}
        </label>
    );
}

/** UNA's switch: 24×44 with a ring; on, a white track with a green knob. */
export function Switch({ checked, onChange, label, disabled }: { checked: boolean; onChange: (on: boolean) => void; label: string; disabled?: boolean }) {
    return (
        <button
            type="button"
            role="switch"
            aria-checked={checked}
            aria-label={label}
            disabled={disabled}
            onClick={() => onChange(!checked)}
            className={`relative inline-flex h-6 w-11 shrink-0 cursor-pointer rounded-full border-2 border-transparent ring-1 ring-gray-300 transition-colors duration-200 ease-in-out focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500 disabled:opacity-50 dark:ring-white/10 ${checked ? 'bg-white dark:bg-white/10' : 'bg-black/10 dark:bg-white/10'}`}
        >
            <span
                className={`pointer-events-none inline-block size-5 rounded-full shadow transition duration-200 ease-in-out ${checked ? 'translate-x-5 bg-green-500' : 'translate-x-0 bg-white dark:bg-gray-500'}`}
            />
        </button>
    );
}

/** A block: UNA's glass surface, 24px corners. */
export function Card({ children, className = '' }: { children: ReactNode; className?: string }) {
    return <section className={`glass rounded-3xl p-4 ${className}`}>{children}</section>;
}

export function PageHeader({ title, description, actions }: { title: string; description?: string; actions?: ReactNode }) {
    return (
        <header className="mb-6 flex flex-wrap items-start justify-between gap-3">
            <div>
                <h1 className="text-xl font-semibold">{title}</h1>
                {description && <p className="mt-1 max-w-2xl text-sm text-muted">{description}</p>}
            </div>
            {actions && <div className="flex gap-2">{actions}</div>}
        </header>
    );
}

/** UNA's informers: tinted, with an inset ring, 16px corners. */
export function Notice({ tone = 'info', children }: { tone?: 'info' | 'error' | 'ok'; children: ReactNode }) {
    const tones = {
        info: 'bg-blue-50 text-blue-800 ring-blue-200 dark:bg-blue-500/10 dark:text-blue-200 dark:ring-blue-500/20',
        error: 'bg-red-50 text-red-800 ring-red-200 dark:bg-red-500/10 dark:text-red-200 dark:ring-red-500/20',
        ok: 'bg-green-50 text-green-800 ring-green-200 dark:bg-green-500/10 dark:text-green-200 dark:ring-green-500/20',
    };
    return <div role={tone === 'error' ? 'alert' : 'status'} className={`rounded-2xl px-3 py-2.5 text-sm ring-1 ring-inset ${tones[tone]}`}>{children}</div>;
}

export function Loading() {
    return <p className="text-sm text-muted">Loading…</p>;
}

export function TextLink({ href, children }: { href: string; children: ReactNode }) {
    return (
        <Link href={href} className="text-link hover:underline">
            {children}
        </Link>
    );
}

/** `a, b ,c` → `['a', 'b', 'c']`; empty → undefined (meaning "everyone"). */
export function parseList(text: string): string[] | undefined {
    const items = text.split(',').map((s) => s.trim()).filter(Boolean);
    return items.length ? items : undefined;
}

export function formatTime(iso: string): string {
    const date = new Date(iso);
    return Number.isNaN(date.getTime()) ? iso : date.toLocaleString();
}
