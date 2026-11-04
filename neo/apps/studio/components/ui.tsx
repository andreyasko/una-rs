'use client';

import Link from 'next/link';
import type { ButtonHTMLAttributes, InputHTMLAttributes, ReactNode, SelectHTMLAttributes, TextareaHTMLAttributes } from 'react';

type Tone = 'primary' | 'plain' | 'danger';

export function Button({ tone = 'plain', className = '', ...props }: ButtonHTMLAttributes<HTMLButtonElement> & { tone?: Tone }) {
    const tones: Record<Tone, string> = {
        primary: 'bg-accent text-accent-ink border-transparent hover:opacity-90',
        plain: 'bg-panel text-ink border-line hover:bg-bg',
        danger: 'bg-panel text-danger border-line hover:bg-bg',
    };
    return (
        <button
            {...props}
            className={`inline-flex items-center justify-center gap-2 rounded-md border px-3 py-1.5 text-sm font-medium disabled:opacity-50 disabled:cursor-not-allowed focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent ${tones[tone]} ${className}`}
        />
    );
}

const control =
    'w-full rounded-md border border-line bg-panel px-3 py-1.5 text-sm text-ink placeholder:text-muted focus:outline-2 focus:outline-accent';

export function Input(props: InputHTMLAttributes<HTMLInputElement>) {
    return <input {...props} className={`${control} ${props.className ?? ''}`} />;
}

export function Textarea(props: TextareaHTMLAttributes<HTMLTextAreaElement>) {
    return <textarea {...props} className={`${control} font-mono text-xs ${props.className ?? ''}`} />;
}

export function Select(props: SelectHTMLAttributes<HTMLSelectElement>) {
    return <select {...props} className={`${control} ${props.className ?? ''}`} />;
}

export function Field({ label, hint, error, children }: { label: string; hint?: string; error?: string; children: ReactNode }) {
    return (
        <label className="block space-y-1">
            <span className="text-sm font-medium">{label}</span>
            {children}
            {hint && !error && <span className="block text-xs text-muted">{hint}</span>}
            {error && <span className="block text-xs text-danger">{error}</span>}
        </label>
    );
}

export function Switch({ checked, onChange, label, disabled }: { checked: boolean; onChange: (on: boolean) => void; label: string; disabled?: boolean }) {
    return (
        <button
            type="button"
            role="switch"
            aria-checked={checked}
            aria-label={label}
            disabled={disabled}
            onClick={() => onChange(!checked)}
            className={`relative inline-flex h-5 w-9 shrink-0 items-center rounded-full transition-colors disabled:opacity-50 ${checked ? 'bg-accent' : 'bg-line'}`}
        >
            <span className={`inline-block size-4 rounded-full bg-white shadow transition-transform ${checked ? 'translate-x-4.5' : 'translate-x-0.5'}`} />
        </button>
    );
}

export function Card({ children, className = '' }: { children: ReactNode; className?: string }) {
    return <section className={`rounded-2xl border border-line bg-panel p-4 ${className}`}>{children}</section>;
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

export function Notice({ tone = 'info', children }: { tone?: 'info' | 'error' | 'ok'; children: ReactNode }) {
    const tones = {
        info: 'border-line text-muted',
        error: 'border-danger/40 text-danger',
        ok: 'border-ok/40 text-ok',
    };
    return <div role={tone === 'error' ? 'alert' : 'status'} className={`rounded-md border px-3 py-2 text-sm ${tones[tone]}`}>{children}</div>;
}

export function Loading() {
    return <p className="text-sm text-muted">Loading…</p>;
}

export function TextLink({ href, children }: { href: string; children: ReactNode }) {
    return (
        <Link href={href} className="text-accent hover:underline">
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
