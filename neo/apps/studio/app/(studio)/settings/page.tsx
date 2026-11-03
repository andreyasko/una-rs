'use client';

import Link from 'next/link';
import { LoadError } from '@/components/load-error';
import { Loading, PageHeader } from '@/components/ui';
import { api } from '@/lib/api';
import { useLoad } from '@/lib/use-load';

export default function SettingsList() {
    const { data, error, loading } = useLoad(() => api.GET('/api/v1/admin/settings'));
    return (
        <>
            <PageHeader title="Settings" description="Each module declares its settings with defaults and validation. Changes reach every server without a restart." />
            {error ? (
                <LoadError error={error} />
            ) : loading && !data ? (
                <Loading />
            ) : (
                <ul className="divide-y divide-line rounded-lg border border-line bg-panel">
                    {data?.map((group) => (
                        <li key={group.key}>
                            <Link href={`/settings/${encodeURIComponent(group.key)}`} className="flex items-center justify-between gap-3 px-4 py-3 hover:bg-bg">
                                <span className="font-mono text-sm">{group.key}</span>
                                <span className="text-sm text-muted">{Object.keys((group.value ?? {}) as object).length} values</span>
                            </Link>
                        </li>
                    ))}
                </ul>
            )}
        </>
    );
}
