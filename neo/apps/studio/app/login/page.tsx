'use client';

import { useRouter } from 'next/navigation';
import { useEffect, useState } from 'react';
import { Button, Card, Field, Input, Notice } from '@/components/ui';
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

    return (
        <main className="flex min-h-screen items-center justify-center p-4">
            <Card className="w-full max-w-sm space-y-5 p-6">
                <div>
                    <h1 className="text-lg font-semibold">Studio</h1>
                    <p className="mt-1 text-sm text-muted">{challenge ? 'Enter the code from your authenticator app.' : 'Sign in with an administrator or moderator account.'}</p>
                </div>
                {challenge ? (
                    <form onSubmit={verify} className="space-y-4">
                        <Field label="Code" hint="Or one of your recovery codes.">
                            <Input inputMode="numeric" autoComplete="one-time-code" value={code} onChange={(e) => setCode(e.target.value)} autoFocus required />
                        </Field>
                        {error && <Notice tone="error">{error}</Notice>}
                        <div className="flex justify-between gap-2">
                            <Button type="button" onClick={() => setChallenge(null)}>Back</Button>
                            <Button type="submit" tone="primary" disabled={busy}>Verify</Button>
                        </div>
                    </form>
                ) : (
                    <form onSubmit={login} className="space-y-4">
                        <Field label="Email">
                            <Input type="email" autoComplete="username" value={email} onChange={(e) => setEmail(e.target.value)} autoFocus required />
                        </Field>
                        <Field label="Password">
                            <Input type="password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} required />
                        </Field>
                        {error && <Notice tone="error">{error}</Notice>}
                        <Button type="submit" tone="primary" disabled={busy} className="w-full">Sign in</Button>
                    </form>
                )}
            </Card>
        </main>
    );
}
