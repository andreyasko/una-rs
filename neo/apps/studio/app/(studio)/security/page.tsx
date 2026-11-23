'use client';

import { useState } from 'react';
import { Button, Card, Field, Input, Notice, PageHeader } from '@/components/ui';
import { api, describe, problemOf, type Schema } from '@/lib/api';
import { useConfirmed } from '@/lib/confirm';
import { useSession } from '@/lib/session';

export default function SecurityPage() {
    const { me, reload } = useSession();
    // Turning two-factor on and off needs a recent confirmation: asked, then sent again.
    const confirmed = useConfirmed();
    const [setup, setSetup] = useState<Schema<'TotpSetup'> | null>(null);
    const [code, setCode] = useState('');
    const [codes, setCodes] = useState<string[] | null>(null);
    const [password, setPassword] = useState('');
    const [offCode, setOffCode] = useState('');
    const [disabling, setDisabling] = useState(false);
    const [error, setError] = useState('');
    const [busy, setBusy] = useState(false);

    const start = async () => {
        setError('');
        setBusy(true);
        const { data, error } = await confirmed(() => api.POST('/api/v1/me/2fa/totp'));
        setBusy(false);
        if (error) setError(describe(error));
        else setSetup(data);
    };

    const confirm = async (event: React.FormEvent) => {
        event.preventDefault();
        setError('');
        setBusy(true);
        const { data, error } = await confirmed(() => api.POST('/api/v1/me/2fa/totp/confirm', { body: { code } }));
        setBusy(false);
        if (error) {
            setError(problemOf(error)?.code === 'invalid_code' ? 'That code is wrong. Check the time on your device and try the next one.' : describe(error));
            return;
        }
        setSetup(null);
        setCode('');
        setCodes(data.codes);
        await reload();
    };

    const disable = async (event: React.FormEvent) => {
        event.preventDefault();
        setError('');
        setBusy(true);
        const { error } = await confirmed(() => api.POST('/api/v1/me/2fa/totp/disable', { body: { password, code: offCode } }));
        setBusy(false);
        if (error) {
            const problem = problemOf(error)?.code;
            setError(problem === 'invalid_credentials' ? 'That password is wrong.'
                : problem === 'invalid_code' ? 'That code is wrong or already used.'
                : describe(error));
            return;
        }
        setPassword('');
        setOffCode('');
        setDisabling(false);
        await reload();
    };

    const on = !!me?.account.two_factor;

    return (
        <>
            <PageHeader title="Security" description="Two-factor authentication for your account. Administrators need it to change the site." />
            <div className="space-y-4">
                {codes && (
                    <Card className="space-y-3">
                        <h2 className="font-medium">Recovery codes</h2>
                        <p className="text-sm text-muted">Each works once in place of a code from your app. Save them somewhere safe now: they won’t be shown again.</p>
                        <ul className="grid grid-cols-1 gap-2 font-mono text-sm sm:grid-cols-2">
                            {codes.map((c) => (
                                <li key={c} className="rounded border border-line px-2 py-1 text-center">{c}</li>
                            ))}
                        </ul>
                        <Button onClick={() => setCodes(null)}>I’ve saved them</Button>
                    </Card>
                )}
                <Card className="space-y-4">
                    <div className="flex items-center justify-between gap-3">
                        <div>
                            <h2 className="font-medium">Authenticator app</h2>
                            <p className="text-sm text-muted">{on ? 'On. Signing in asks for a code.' : 'Off.'}</p>
                        </div>
                        {!on && !setup && (
                            <Button tone="primary" onClick={start} disabled={busy}>Set up</Button>
                        )}
                        {on && !disabling && <Button tone="danger" onClick={() => setDisabling(true)}>Turn off</Button>}
                    </div>
                    {setup && (
                        <form onSubmit={confirm} className="space-y-4 border-t border-line pt-4">
                            <p className="text-sm">Add this key to your authenticator app, then enter the six-digit code it shows.</p>
                            <code className="block break-all rounded-md bg-bg px-3 py-2 font-mono text-sm select-all">{setup.secret}</code>
                            <Field label="Code">
                                <Input inputMode="numeric" autoComplete="one-time-code" value={code} onChange={(e) => setCode(e.target.value)} required autoFocus />
                            </Field>
                            <div className="flex gap-2">
                                <Button type="submit" tone="primary" disabled={busy}>Turn on</Button>
                                <Button type="button" onClick={() => setSetup(null)}>Cancel</Button>
                            </div>
                        </form>
                    )}
                    {disabling && (
                        <form onSubmit={disable} className="space-y-4 border-t border-line pt-4">
                            <Field label="Password">
                                <Input type="password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} required autoFocus />
                            </Field>
                            <Field label="Code" hint="From your authenticator app, or a recovery code.">
                                <Input autoComplete="one-time-code" value={offCode} onChange={(e) => setOffCode(e.target.value)} required />
                            </Field>
                            <div className="flex gap-2">
                                <Button type="submit" tone="danger" disabled={busy}>Turn off two-factor</Button>
                                <Button type="button" onClick={() => setDisabling(false)}>Cancel</Button>
                            </div>
                        </form>
                    )}
                    {error && <Notice tone="error">{error}</Notice>}
                </Card>
            </div>
        </>
    );
}
