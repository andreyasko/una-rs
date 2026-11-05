'use client';

import { useRouter } from 'next/navigation';
import { useEffect, useState } from 'react';
import { Button, Field, Input, Notice } from '@/components/ui';
import { api, describe, problemOf } from '@/lib/api';
import { useSession } from '@/lib/session';

export default function LoginPage() {
    const router = useRouter();
    const { me, reload } = useSession();
    const [email, setEmail] = useState('');
    const [password, setPassword] = useState('');
    const [challenge, setChallenge] = useState<string | null>(null);
    const [code, setCode] = useState('');
    const [error, setError] = useState('');
    const [busy, setBusy] = useState(false);

    useEffect(() => {
        if (me) router.replace('/');
    }, [me, router]);

    const signedIn = async () => {
        await reload();
        router.replace('/');
    };

    const login = async (event: React.FormEvent) => {
        event.preventDefault();
        setBusy(true);
        setError('');
        const { data, error } = await api.POST('/api/v1/auth/login', { body: { email, password, client: 'web' } });
        setBusy(false);
        if (error) {
            const code = problemOf(error)?.code;
            setError(
                code === 'invalid_credentials'
                    ? 'That email and password don’t match an account.'
                    : code === 'rate_limited'
                        ? 'Too many attempts. Try again in a few minutes.'
                        : describe(error),
            );
            return;
        }
        if (data.status === 'two_factor_required') setChallenge(data.challenge);
        else await signedIn();
    };

    const verify = async (event: React.FormEvent) => {
        event.preventDefault();
        if (!challenge) return;
        setBusy(true);
        setError('');
        const { error } = await api.POST('/api/v1/auth/2fa/verify', { body: { challenge, code } });
        setBusy(false);
        if (error) {
            const code = problemOf(error)?.code;
            if (code === 'invalid_token') {
                setChallenge(null);
                setError('That took too long. Sign in again.');
            } else {
                setError(code === 'invalid_code' ? 'That code is wrong or already used.' : describe(error));
            }
            return;
        }
        await signedIn();
    };

    const site = process.env.NEXT_PUBLIC_SITE_URL;
    return (
        // UNA Studio's sign-in (studio/template/login.html): a white card on gray-200.
        <main className="flex min-h-screen items-center justify-center bg-bg p-4">
            <div className="w-full max-w-[27rem] overflow-hidden rounded-3xl bg-white ring-1 ring-white/50 ring-inset smooth-shadow-lg dark:bg-[#1a1a1a] dark:ring-white/5">
                <div className="space-y-5 p-6">
                    <div>
                        <h1 className="text-xl font-semibold text-gray-900 dark:text-white">Login</h1>
                        <p className="mt-0.5 text-sm text-gray-500 dark:text-gray-400">
                            {challenge ? 'Enter the code from your authenticator app.' : 'Enter your email and password to login to Studio.'}
                        </p>
                    </div>
                    {challenge ? (
                        <form onSubmit={verify} className="space-y-4">
                            <Field label="Code" hint="Or one of your recovery codes.">
                                <Input inputMode="numeric" autoComplete="one-time-code" value={code} onChange={(e) => setCode(e.target.value)} autoFocus required className="!h-11 !rounded-xl !text-base" />
                            </Field>
                            {error && <Notice tone="error">{error}</Notice>}
                            <div className="flex justify-between gap-2">
                                <Button type="button" size="form" onClick={() => setChallenge(null)}>Back</Button>
                                <Button type="submit" tone="primary" size="form" disabled={busy}>Verify</Button>
                            </div>
                        </form>
                    ) : (
                        <form onSubmit={login} className="space-y-4">
                            <Field label="Email address">
                                <Input type="email" autoComplete="username" placeholder="operator@example.com" value={email} onChange={(e) => setEmail(e.target.value)} autoFocus required className="!h-11 !rounded-xl !text-base" />
                            </Field>
                            <Field label="Password">
                                <Input type="password" autoComplete="current-password" placeholder="your password" value={password} onChange={(e) => setPassword(e.target.value)} required className="!h-11 !rounded-xl !text-base" />
                            </Field>
                            {error && <Notice tone="error">{error}</Notice>}
                            <Button type="submit" tone="primary" size="form" disabled={busy} className="w-full">Sign in</Button>
                        </form>
                    )}
                </div>
                {site && !challenge && (
                    <div className="border-t border-black/5 p-6 dark:border-white/5">
                        <a href={`${site}/forgot-password`} className="plate flex h-11 w-full items-center justify-center rounded-xl text-base font-medium">
                            Forgot password?
                        </a>
                    </div>
                )}
            </div>
        </main>
    );
}
