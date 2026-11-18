'use client';

import Link from 'next/link';
import { cloneElement, isValidElement, useId } from 'react';
import type { ButtonHTMLAttributes, InputHTMLAttributes, ReactElement, ReactNode, SelectHTMLAttributes, TextareaHTMLAttributes } from 'react';

type Tone = 'primary' | 'plain' | 'danger';

/**
 * UNA's buttons: gradient plates with a double hairline, 36px (44px with
 * `size="form"`), pressed to 96%. Primary is the neutral dark plate; UNA
 * has no danger button, so destructive ones are plain plates in red.
 */
export function Button({ tone = 'plain', size = 'regular', className = '', ...props }: ButtonHTMLAttributes<HTMLButtonElement> & {
    tone?: Tone;
    size?: 'regular' | 'form' | 'mini';
}) {
    const tones: Record<Tone, string> = {
        primary: 'plate plate-primary',
        plain: 'plate',
        danger: 'plate text-danger',
    };
    const sizes = {
        regular: 'h-9 px-3 rounded-lg text-sm leading-5',
        form: 'h-11 px-4 rounded-xl text-base leading-6',
        mini: 'h-7 px-2.5 rounded-md text-xs',
    };
    return (
        <button
            {...props}
            className={`inline-flex items-center justify-center gap-2 font-medium whitespace-nowrap disabled:cursor-not-allowed focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent ${sizes[size]} ${tones[tone]} ${className}`}
        />
    );
}

/**
 * UNA's fields: a black/5 fill with an inset ring and no border. 16px text on
 * phones, so iOS doesn't zoom the page when one is focused.
 */
const control = 'field w-full rounded-lg px-3 h-9 text-base sm:text-sm font-medium';

export function Input(props: InputHTMLAttributes<HTMLInputElement>) {
    return <input {...props} className={`${control} ${props.className ?? ''}`} />;
}

export function Textarea(props: TextareaHTMLAttributes<HTMLTextAreaElement>) {
    return <textarea {...props} className={`field w-full rounded-lg px-3 py-2 font-mono text-base sm:text-xs ${props.className ?? ''}`} />;
}

export function Select(props: SelectHTMLAttributes<HTMLSelectElement>) {
    return <select {...props} className={`${control} ${props.className ?? ''}`} />;
}

/**
 * A caption above its field, help below in 12px gray; errors in red. The
 * caption labels the control; help and errors describe it, and an error marks
 * it invalid.
 */
export function Field({ label, hint, error, children }: { label: string; hint?: string; error?: string; children: ReactNode }) {
    const id = useId();
    const child = isValidElement(children) ? (children as ReactElement<{ id?: string; 'aria-describedby'?: string; 'aria-invalid'?: boolean }>) : null;
    const controlId = child?.props.id ?? `${id}-control`;
    const describedBy = error ? `${id}-error` : hint ? `${id}-hint` : undefined;
    return (
        <div className="space-y-[5px]">
            <label htmlFor={child ? controlId : undefined} className="block text-sm text-gray-700 dark:text-gray-300">
                {label}
            </label>
            {child ? cloneElement(child, { id: controlId, 'aria-describedby': describedBy, 'aria-invalid': error ? true : undefined }) : children}
            {hint && !error && <p id={`${id}-hint`} className="mt-1 text-xs text-gray-600 text-pretty dark:text-gray-400">{hint}</p>}
            {error && <p id={`${id}-error`} className="mt-1 text-xs italic text-danger">{error}</p>}
        </div>
    );
}

/**
 * UNA's switch: 24×44 with a ring; on, a white track with a green knob. Ring and knob hold 3:1.
 * It is named by `label`, or by the visible text `labelledBy` points to; `describedBy` points
 * to a line about it, such as why it can't be changed.
 */
export function Switch({ checked, onChange, label, labelledBy, describedBy, id, disabled }: {
    checked: boolean;
    onChange: (on: boolean) => void;
    label?: string;
    labelledBy?: string;
    describedBy?: string;
    id?: string;
    disabled?: boolean;
}) {
    return (
        <button
            type="button"
            role="switch"
            id={id}
            aria-checked={checked}
            aria-label={labelledBy ? undefined : label}
            aria-labelledby={labelledBy}
            aria-describedby={describedBy}
            disabled={disabled}
            onClick={() => onChange(!checked)}
            className={`relative inline-flex h-6 w-11 shrink-0 cursor-pointer rounded-full border-2 border-transparent ring-1 ring-gray-500 transition-colors duration-200 ease-in-out focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent disabled:opacity-50 dark:ring-white/30 ${checked ? 'bg-white dark:bg-white/10' : 'bg-black/10 dark:bg-white/10'}`}
        >
            <span
                className={`pointer-events-none inline-block size-5 rounded-full shadow transition duration-200 ease-in-out ${checked ? 'translate-x-5 bg-green-600' : 'translate-x-0 bg-white dark:bg-gray-500'}`}
            />
        </button>
    );
}

/** A block: UNA's glass surface, 24px corners. */
export function Card({ children, className = '' }: { children: ReactNode; className?: string }) {
    return <section className={`glass rounded-3xl p-4 ${className}`}>{children}</section>;
}

/** `titleLang` is the title's language when it isn't Studio's, such as a language's own name. */
export function PageHeader({ title, titleLang, description, actions }: { title: string; titleLang?: string; description?: string; actions?: ReactNode }) {
    return (
        <header className="mb-6 flex flex-wrap items-start justify-between gap-3">
            <div>
                <h1 lang={titleLang} className="text-xl font-semibold text-balance">{title}</h1>
                {description && <p className="mt-1 max-w-2xl text-sm text-muted text-pretty">{description}</p>}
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

/** A word or two beside a name, saying what it is: "Default", "Built in". `warn` for one that needs attention. */
export function Badge({ children, tone = 'plain' }: { children: ReactNode; tone?: 'plain' | 'warn' }) {
    const tones = { plain: 'bg-bg text-muted', warn: 'bg-red-50 text-red-800 dark:bg-red-500/10 dark:text-red-200' };
    return <span className={`rounded px-1.5 py-0.5 text-xs ${tones[tone]}`}>{children}</span>;
}

export function Loading() {
    return <p className="text-sm text-muted">Loading…</p>;
}

export function TextLink({ href, children }: { href: string; children: ReactNode }) {
    return (
        <Link href={href} className="text-link underline decoration-link/40 underline-offset-2 hover:decoration-link">
            {children}
        </Link>
    );
}

/** `a, b ,c` → `['a', 'b', 'c']`; empty → undefined (meaning "everyone"). */
export function parseList(text: string): string[] | undefined {
    const items = text.split(',').map((s) => s.trim()).filter(Boolean);
    return items.length ? items : undefined;
}

/** A date and time in the viewer's locale, in figures that keep their width. */
export function Time({ iso }: { iso: string }) {
    return (
        <time dateTime={iso} className="tabular-nums">
            {formatTime(iso)}
        </time>
    );
}

export function formatTime(iso: string): string {
    const date = new Date(iso);
    return Number.isNaN(date.getTime()) ? iso : date.toLocaleString();
}
