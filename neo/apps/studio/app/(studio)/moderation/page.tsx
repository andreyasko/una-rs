'use client';

import { useState } from 'react';
import { LoadError } from '@/components/load-error';
import { Button, Card, Loading, Notice, PageHeader, formatTime } from '@/components/ui';
import { api, describe, type Schema } from '@/lib/api';
import { useLoad } from '@/lib/use-load';

type Resolution = Schema<'ReportResolution'>;

const RESOLUTIONS: { action: Resolution; label: string; tone: 'plain' | 'danger' }[] = [
    { action: 'dismiss', label: 'Dismiss', tone: 'plain' },
    { action: 'reject', label: 'Hide item', tone: 'danger' },
    { action: 'delete', label: 'Delete item', tone: 'danger' },
];

export default function ModerationPage() {
    const [tab, setTab] = useState<'reports' | 'pending'>('reports');
    return (
        <>
            <PageHeader title="Moderation" />
            <div role="tablist" aria-label="Queues" className="mb-4 flex gap-1 border-b border-line">
                {(['reports', 'pending'] as const).map((t) => (
                    <button
                        key={t}
                        role="tab"
                        type="button"
                        aria-selected={tab === t}
                        onClick={() => setTab(t)}
                        className={`-mb-px border-b-2 px-3 py-2 text-sm ${tab === t ? 'border-accent font-medium text-ink' : 'border-transparent text-muted hover:text-ink'}`}
                    >
                        {t === 'reports' ? 'Reports' : 'Waiting for approval'}
                    </button>
                ))}
            </div>
            <div role="tabpanel">{tab === 'reports' ? <Reports /> : <Pending />}</div>
        </>
    );
}

function Reports() {
    const [cursor, setCursor] = useState<string | undefined>(undefined);
    const { data, error, loading, reload } = useLoad(
        () => api.GET('/api/v1/moderation/reports', { params: { query: { cursor, limit: 25 } } }),
        [cursor],
    );
    const [actionError, setActionError] = useState<unknown>(null);

    const resolve = async (id: string, action: Resolution) => {
        setActionError(null);
        const { error } = await api.POST('/api/v1/moderation/reports/{id}/resolve', { params: { path: { id } }, body: { action } });
        if (error) setActionError(error);
        await reload();
    };

    if (error) return <LoadError error={error} />;
    if (loading && !data) return <Loading />;
    if (!data?.items.length) return <p className="text-sm text-muted">No open reports.</p>;
    return (
        <div className="space-y-3">
            {actionError ? <Notice tone="error">{describe(actionError)}</Notice> : null}
            {data.items.map((report) => (
                <Card key={report.id} className="space-y-3">
                    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-sm">
                        <span className="font-medium">{report.reason}</span>
                        <span className="text-muted">on {report.target_kind}</span>
                        <span className="font-mono text-xs text-muted">{report.target_id}</span>
                        {report.reports_on_target > 1 && <span className="rounded bg-bg px-1.5 py-0.5 text-xs">{report.reports_on_target} reports</span>}
                        <span className="ml-auto text-xs text-muted">{formatTime(report.created_at)}</span>
                    </div>
                    {report.note && <p className="text-sm whitespace-pre-wrap">{report.note}</p>}
                    <div className="flex flex-wrap gap-2">
                        {RESOLUTIONS.map((r) => (
                            <Button key={r.action} tone={r.tone} onClick={() => void resolve(report.id, r.action)}>{r.label}</Button>
                        ))}
                    </div>
                </Card>
            ))}
            {data.next_cursor && <Button onClick={() => setCursor(data.next_cursor ?? undefined)}>Older reports</Button>}
        </div>
    );
}

function Pending() {
    const [cursor, setCursor] = useState<string | undefined>(undefined);
    const { data, error, loading, reload } = useLoad(
        () => api.GET('/api/v1/moderation/pending', { params: { query: { cursor, limit: 25 } } }),
        [cursor],
    );
    const [actionError, setActionError] = useState<unknown>(null);

    const decide = async (id: string, decision: Schema<'Decision'>) => {
        setActionError(null);
        const { error } = await api.POST('/api/v1/posts/{id}/moderation', { params: { path: { id } }, body: { decision } });
        if (error) setActionError(error);
        await reload();
    };

    if (error) return <LoadError error={error} />;
    if (loading && !data) return <Loading />;
    if (!data?.items.length) return <p className="text-sm text-muted">Nothing is waiting for approval.</p>;
    return (
        <div className="space-y-3">
            {actionError ? <Notice tone="error">{describe(actionError)}</Notice> : null}
            {data.items.map((item) => (
                <Card key={item.id} className="space-y-2">
                    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-sm">
                        <span className="rounded bg-bg px-1.5 py-0.5 text-xs">{item.kind}</span>
                        <span className="font-medium">{item.author?.display_name ?? 'Unknown author'}</span>
                        <span className="ml-auto text-xs text-muted">{formatTime(item.created_at)}</span>
                    </div>
                    {item.card.title && <div className="font-medium">{item.card.title}</div>}
                    <p className="line-clamp-4 text-sm text-muted">{item.card.text}</p>
                    {item.kind === 'post' ? (
                        <div className="flex gap-2">
                            <Button tone="primary" onClick={() => void decide(item.id, 'approve')}>Approve</Button>
                            <Button tone="danger" onClick={() => void decide(item.id, 'reject')}>Reject</Button>
                        </div>
                    ) : (
                        <p className="text-xs text-muted">Studio can’t approve {item.kind} items yet.</p>
                    )}
                </Card>
            ))}
            {data.next_cursor && <Button onClick={() => setCursor(data.next_cursor ?? undefined)}>Older items</Button>}
        </div>
    );
}
