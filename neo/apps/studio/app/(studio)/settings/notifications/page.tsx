'use client';

import { useState } from 'react';
import { LoadError } from '@/components/load-error';
import { Loading, Notice, PageHeader, Select } from '@/components/ui';
import { api, describe, type Schema } from '@/lib/api';
import { useConfirmed } from '@/lib/confirm';
import { useLoad } from '@/lib/use-load';

type Kind = Schema<'NotificationDefault'>;
type Channel = Schema<'Channel'>;
type ChannelDefault = Schema<'ChannelDefault'>;

const CHANNELS: { id: Channel; title: string }[] = [
    { id: 'in_app', title: 'On site' },
    { id: 'email', title: 'Email' },
    { id: 'push', title: 'Push' },
];

/** UNA's notification setting types, in its order. */
const GROUPS: { id: Schema<'NotificationGroup'>; title: string }[] = [
    { id: 'personal', title: 'Activity related to the member' },
    { id: 'following', title: 'Activity by members and in items they follow' },
    { id: 'context', title: 'Activity in spaces they follow' },
    { id: 'other', title: 'Other activity' },
];

type Choice = 'on' | 'off' | 'blocked';

function choiceOf(c: ChannelDefault): Choice {
    return !c.allowed ? 'blocked' : c.enabled ? 'on' : 'off';
}

/**
 * The site's notification defaults, as UNA's Studio → Notifications → Settings:
 * for each kind and channel, what members get until they choose, or that it
 * never goes out there (UNA's inactive setting), whatever they chose.
 */
export default function NotificationDefaultsPage() {
    const confirmed = useConfirmed();
    const { data, error, loading, setData } = useLoad(() => api.GET('/api/v1/admin/notifications/defaults'));
    const [saveError, setSaveError] = useState<unknown>(null);
    const [busy, setBusy] = useState(false);

    const save = async (kind: Kind, channel: ChannelDefault, choice: Choice) => {
        setBusy(true);
        setSaveError(null);
        try {
            const result = await confirmed(() =>
                api.PUT('/api/v1/admin/notifications/defaults', {
                    body: {
                        changes: [
                            {
                                kind: kind.kind,
                                channel: channel.channel,
                                // Switched off keeps the default it had for when it's back.
                                enabled: choice === 'blocked' ? channel.enabled : choice === 'on',
                                allowed: choice !== 'blocked',
                            },
                        ],
                    },
                }),
            );
            if (result.error) setSaveError(result.error);
            else if (result.data) setData(result.data);
        } catch (e) {
            // The request itself failed: no answer to show.
            setSaveError(e);
        } finally {
            setBusy(false);
        }
    };

    return (
        <>
            <PageHeader
                title="Notifications"
                description="What members get for each kind of notification until they choose for themselves in Settings → Notifications. Not sent switches a channel off for a kind for everyone, whatever they chose."
            />
            {saveError ? <div className="mb-4"><Notice tone="error">{describe(saveError)}</Notice></div> : null}
            {error ? (
                <LoadError error={error} />
            ) : loading && !data ? (
                <Loading />
            ) : (
                <div className="space-y-6">
                    {GROUPS.map((group) => {
                        const kinds = (data ?? []).filter((k) => k.group === group.id);
                        if (!kinds.length) return null;
                        return (
                            <section key={group.id} className="space-y-2">
                                <h2 className="text-sm font-medium">{group.title}</h2>
                                <div className="overflow-x-auto rounded-lg border border-line bg-panel">
                                    <table className="w-full text-sm">
                                        <thead>
                                            <tr className="border-b border-line text-left text-xs text-muted">
                                                <th scope="col" className="px-3 py-2 font-medium">Kind</th>
                                                {CHANNELS.map((c) => (
                                                    <th key={c.id} scope="col" className="px-2 py-2 font-medium">{c.title}</th>
                                                ))}
                                            </tr>
                                        </thead>
                                        <tbody className="divide-y divide-line">
                                            {kinds.map((kind) => (
                                                <tr key={kind.kind}>
                                                    <th scope="row" className="px-3 py-2 text-left font-normal">
                                                        <div className="font-mono text-xs text-ink">{kind.kind}</div>
                                                        <div className="text-xs text-muted">{kind.description}</div>
                                                    </th>
                                                    {CHANNELS.map((c) => {
                                                        const channel = kind.channels.find((x) => x.channel === c.id);
                                                        if (!channel) return <td key={c.id} className="px-2 py-2 text-xs text-muted">–</td>;
                                                        const choice = choiceOf(channel);
                                                        const declared: Choice = channel.declared ? 'on' : 'off';
                                                        const mark = (value: Choice) => (value === declared ? ' (default)' : '');
                                                        return (
                                                            <td key={c.id} className="px-2 py-2">
                                                                <Select
                                                                    aria-label={`${kind.kind} by ${c.title}`}
                                                                    value={choice}
                                                                    disabled={busy}
                                                                    onChange={(e) => void save(kind, channel, e.target.value as Choice)}
                                                                    className={`min-w-36 text-xs ${choice === 'on' ? 'text-ok' : 'text-muted'} ${choice !== declared ? 'font-semibold' : ''}`}
                                                                >
                                                                    <option value="on">{`On${mark('on')}`}</option>
                                                                    <option value="off">{`Off${mark('off')}`}</option>
                                                                    <option value="blocked">Not sent</option>
                                                                </Select>
                                                            </td>
                                                        );
                                                    })}
                                                </tr>
                                            ))}
                                        </tbody>
                                    </table>
                                </div>
                            </section>
                        );
                    })}
                </div>
            )}
        </>
    );
}
