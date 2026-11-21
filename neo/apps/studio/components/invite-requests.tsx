'use client';

import { useState } from 'react';
import { api, describe, type Schema } from '@/lib/api';
import { useConfirmed } from '@/lib/confirm';
import { useTopic } from '@/lib/live';
import { useLoad } from '@/lib/use-load';
import { LoadError } from './load-error';
import { Button, Card, Loading, Notice, Time } from './ui';

type Status = Schema<'InvitationRequestStatus'>;

const TABS: { status: Status; label: string }[] = [
    { status: 'pending', label: 'Waiting' },
    { status: 'approved', label: 'Approved' },
    { status: 'rejected', label: 'Rejected' },
];

/** Requests for an invitation, for invite-only sites; approving one emails an invitation. */
export function InviteRequests() {
    const [status, setStatus] = useState<Status>('pending');
    const [cursor, setCursor] = useState<string | undefined>(undefined);
    const { data, error, loading, reload } = useLoad(
        () => api.GET('/api/v1/invites/requests', { params: { query: { status, cursor, limit: 25 } } }),
        [status, cursor],
    );
    useTopic('queue.invites', () => void reload());
    const [actionError, setActionError] = useState<unknown>(null);
    // Studio's extensions part decides as an admin change, after a recent
    // confirmation; member staff with `invites.manage` aren't asked.
    const confirmed = useConfirmed();

    const decide = async (id: string, decision: Schema<'InvitationRequestDecision'>) => {
        setActionError(null);
        const { error } = await confirmed(() => api.POST('/api/v1/invites/requests/{id}', { params: { path: { id } }, body: { decision } }));
        if (error) setActionError(error);
        await reload();
    };

    return (
        <div className="space-y-4">
            <div role="tablist" aria-label="Requests" className="flex gap-1 border-b border-line">
                {TABS.map((tab) => (
                    <button
                        key={tab.status}
                        role="tab"
                        type="button"
                        aria-selected={status === tab.status}
                        onClick={() => {
                            setStatus(tab.status);
                            setCursor(undefined);
                        }}
                        className={`-mb-px border-b-2 px-3 py-2 text-sm ${status === tab.status ? 'border-accent font-medium text-ink' : 'border-transparent text-muted hover:text-ink'}`}
                    >
                        {tab.label}
                    </button>
                ))}
            </div>
            {error ? (
                <LoadError error={error} />
            ) : loading && !data ? (
                <Loading />
            ) : !data?.items.length ? (
                <p className="text-sm text-muted">No requests here. People ask on the Request an invitation page while joining is invite-only.</p>
            ) : (
                <div className="space-y-3">
                    {actionError ? <Notice tone="error">{describe(actionError)}</Notice> : null}
                    {data.items.map((request) => (
                        <Card key={request.id} className="space-y-2">
                            <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-sm">
                                <span className="font-medium">{request.name}</span>
                                <span className="text-muted">{request.email}</span>
                                <span className="ml-auto text-xs text-muted"><Time iso={request.created_at} /></span>
                            </div>
                            {request.note && <p className="text-sm text-muted">{request.note}</p>}
                            {request.status === 'pending' && (
                                <div className="flex gap-2">
                                    <Button tone="primary" onClick={() => void decide(request.id, 'approve')}>Approve and invite</Button>
                                    <Button tone="danger" onClick={() => void decide(request.id, 'reject')}>Reject</Button>
                                </div>
                            )}
                        </Card>
                    ))}
                    {data.next_cursor && <Button onClick={() => setCursor(data.next_cursor ?? undefined)}>Older requests</Button>}
                </div>
            )}
        </div>
    );
}
