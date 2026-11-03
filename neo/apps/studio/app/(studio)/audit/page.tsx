'use client';

import { useState } from 'react';
import { LoadError } from '@/components/load-error';
import { Button, Loading, PageHeader, formatTime } from '@/components/ui';
import { api, type Schema } from '@/lib/api';
import { useLoad } from '@/lib/use-load';

type Entry = Schema<'AuditEntry'>;

export default function AuditPage() {
    const [pages, setPages] = useState<Entry[][]>([]);
    const [cursor, setCursor] = useState<string | undefined>(undefined);
    const { data, error, loading } = useLoad(async () => {
        const result = await api.GET('/api/v1/admin/audit', { params: { query: { cursor, limit: 50 } } });
        if (result.data) setPages((all) => (cursor ? [...all, result.data.items] : [result.data.items]));
        return result;
    }, [cursor]);
    const entries = pages.flat();

    return (
        <>
            <PageHeader title="Audit log" description="Administrative changes, newest first." />
            {error ? (
                <LoadError error={error} />
            ) : loading && !entries.length ? (
                <Loading />
            ) : !entries.length ? (
                <p className="text-sm text-muted">Nothing yet.</p>
            ) : (
                <div className="space-y-3">
                    <div className="overflow-x-auto rounded-lg border border-line bg-panel">
                        <table className="w-full text-sm">
                            <thead>
                                <tr className="border-b border-line text-left text-xs text-muted">
                                    <th scope="col" className="px-3 py-2 font-medium">When</th>
                                    <th scope="col" className="px-3 py-2 font-medium">Action</th>
                                    <th scope="col" className="px-3 py-2 font-medium">Target</th>
                                    <th scope="col" className="px-3 py-2 font-medium">Account</th>
                                    <th scope="col" className="px-3 py-2 font-medium">Details</th>
                                </tr>
                            </thead>
                            <tbody className="divide-y divide-line align-top">
                                {entries.map((entry) => (
                                    <tr key={entry.id}>
                                        <td className="px-3 py-2 whitespace-nowrap text-muted">{formatTime(entry.created_at)}</td>
                                        <td className="px-3 py-2 font-mono text-xs">{entry.action}</td>
                                        <td className="px-3 py-2 font-mono text-xs">{entry.target}</td>
                                        <td className="px-3 py-2 font-mono text-xs text-muted">{entry.account_id ?? '–'}</td>
                                        <td className="max-w-md px-3 py-2">
                                            <code className="line-clamp-3 font-mono text-xs break-all text-muted">{JSON.stringify(entry.details)}</code>
                                        </td>
                                    </tr>
                                ))}
                            </tbody>
                        </table>
                    </div>
                    {data?.next_cursor && <Button onClick={() => setCursor(data.next_cursor ?? undefined)} disabled={loading}>Older entries</Button>}
                </div>
            )}
        </>
    );
}
