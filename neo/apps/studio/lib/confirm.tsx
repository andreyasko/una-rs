'use client';

import { createContext, useCallback, useContext, useRef, useState } from 'react';
import { Button, Field, Input, Notice } from '@/components/ui';
import { api, describe, problemOf } from './api';
import { useSession } from './session';

type Result = { error?: unknown };

/**
 * Runs an admin change; when una-rs answers `confirmation_required`, asks for the
 * password (and a code with two-factor on), confirms, and runs it once more.
 */
type Confirmed = <T extends Result>(change: () => Promise<T>) => Promise<T>;

const ConfirmContext = createContext<Confirmed>((change) => change());

export function useConfirmed(): Confirmed {
    return useContext(ConfirmContext);
}

export function ConfirmProvider({ children }: { children: React.ReactNode }) {
    const { me } = useSession();
    const [open, setOpen] = useState(false);
    const [password, setPassword] = useState('');
    const [code, setCode] = useState('');
    const [error, setError] = useState('');
    const [busy, setBusy] = useState(false);
    const settle = useRef<((confirmed: boolean) => void) | null>(null);

    const ask = useCallback(
        () =>
            new Promise<boolean>((resolve) => {
                settle.current = resolve;
                setPassword('');
                setCode('');
                setError('');
                setOpen(true);
            }),
        [],
    );

    const finish = (confirmed: boolean) => {
        setOpen(false);
        settle.current?.(confirmed);
        settle.current = null;
    };

    const submit = async (event: React.FormEvent) => {
        event.preventDefault();
        setBusy(true);
        const { error } = await api.POST('/api/v1/me/confirm', {
            body: { password, code: code || undefined },
        });
        setBusy(false);
        if (error) {
            const problem = problemOf(error);
            setError(
                problem?.code === 'invalid_credentials'
                    ? 'That password is wrong.'
                    : problem?.code === 'invalid_code'
                        ? 'That code is wrong or already used.'
                        : describe(error),
            );
            return;
        }
        finish(true);
    };

    const run: Confirmed = useCallback(
        async (change) => {
            const first = await change();
            if (problemOf(first.error)?.code !== 'confirmation_required') return first;
            if (!(await ask())) return first;
            return change();
        },
        [ask],
    );

    return (
        <ConfirmContext.Provider value={run}>
            {children}
            {open && (
                <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-4" role="presentation">
                    <form
                        role="dialog"
                        aria-modal="true"
                        aria-labelledby="confirm-title"
                        onSubmit={submit}
                        className="w-full max-w-sm space-y-4 rounded-lg border border-line bg-panel p-5 shadow-xl"
                    >
                        <div>
                            <h2 id="confirm-title" className="text-base font-semibold">Confirm it's you</h2>
                            <p className="mt-1 text-sm text-muted">Changes need your password again. You won't be asked for the next ten minutes.</p>
                        </div>
                        <Field label="Password">
                            <Input type="password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} autoFocus required />
                        </Field>
                        {me?.account.two_factor && (
                            <Field label="Code" hint="From your authenticator app, or a recovery code.">
                                <Input inputMode="numeric" autoComplete="one-time-code" value={code} onChange={(e) => setCode(e.target.value)} required />
                            </Field>
                        )}
                        {error && <Notice tone="error">{error}</Notice>}
                        <div className="flex justify-end gap-2">
                            <Button type="button" onClick={() => finish(false)}>Cancel</Button>
                            <Button type="submit" tone="primary" disabled={busy}>Confirm</Button>
                        </div>
                    </form>
                </div>
            )}
        </ConfirmContext.Provider>
    );
}
