'use client';

import Link from 'next/link';
import { useState } from 'react';
import { LoadError } from '@/components/load-error';
import { Loading, Notice, PageHeader, Switch } from '@/components/ui';
import { api, describe } from '@/lib/api';
import { useConfirmed } from '@/lib/confirm';
import { useLoad } from '@/lib/use-load';

export default function ModulesPage() {
    const confirmed = useConfirmed();
    const { data, error, loading, reload } = useLoad(() => api.GET('/api/v1/admin/modules'));
    const [saveError, setSaveError] = useState<unknown>(null);
    const [busy, setBusy] = useState<string | null>(null);

    const toggle = async (name: string, enabled: boolean) => {
        setBusy(name);
        setSaveError(null);
        const result = await confirmed(() =>
            api.PUT('/api/v1/admin/modules/{name}', { params: { path: { name } }, body: { enabled } }),
        );
        setBusy(null);
        if (result.error) setSaveError(result.error);
        await reload();
    };

    return (
        <>
            <PageHeader title="Modules" description="Modules are built into the server. Turning one off hides its routes, blocks and forms; its data stays." />
            {saveError ? <div className="mb-4"><Notice tone="error">{describe(saveError)}</Notice></div> : null}
            {error ? (
                <LoadError error={error} />
            ) : loading && !data ? (
                <Loading />
            ) : (
                <ul className="divide-y divide-line rounded-lg border border-line bg-panel">
                    {data?.map((module) => (
                        <li key={module.name} className="flex items-center justify-between gap-4 px-4 py-3">
                            <div className="min-w-0">
                                <div className="flex items-center gap-2">
                                    {module.core ? (
                                        <span className="font-mono text-sm">{module.name}</span>
                                    ) : (
                                        <Link href={`/apps/${encodeURIComponent(module.name)}`} className="font-mono text-sm text-accent hover:underline">
                                            {module.name}
                                        </Link>
                                    )}
                                    <span className="text-xs text-muted">{module.version}</span>
                                    {module.core && <span className="rounded bg-bg px-1.5 py-0.5 text-xs text-muted">core</span>}
                                </div>
                                {module.depends_on.length > 0 && <div className="text-xs text-muted">Needs {module.depends_on.join(', ')}</div>}
                            </div>
                            <Switch
                                label={`${module.name} enabled`}
                                checked={module.enabled}
                                disabled={module.core || busy === module.name}
                                onChange={(on) => void toggle(module.name, on)}
                            />
                        </li>
                    ))}
                </ul>
            )}
        </>
    );
}
