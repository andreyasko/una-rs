'use client';

import type { ReactNode } from 'react';
import { LoadError } from '@/components/load-error';
import { Loading, formatTime } from '@/components/ui';
import { api, type Schema } from '@/lib/api';
import { useTopic } from '@/lib/live';
import { useLoad } from '@/lib/use-load';

const number = new Intl.NumberFormat();

function bytes(n: number): string {
    const units = ['B', 'KB', 'MB', 'GB', 'TB'];
    let value = n;
    let unit = 0;
    while (value >= 1024 && unit < units.length - 1) {
        value /= 1024;
        unit += 1;
    }
    return `${value.toFixed(value < 10 && unit > 0 ? 1 : 0)} ${units[unit]}`;
}

function Block({ title, children }: { title: string; children: ReactNode }) {
    return (
        <section className="rounded-3xl bg-panel/70 p-5 shadow-sm ring-1 ring-line">
            <h2 className="mb-4 text-sm font-semibold">{title}</h2>
            {children}
        </section>
    );
}

function Figures({ items }: { items: [string, ReactNode][] }) {
    return (
        <dl className="grid grid-cols-2 gap-x-6 gap-y-4">
            {items.map(([label, value]) => (
                <div key={label}>
                    <dt className="text-xs text-muted">{label}</dt>
                    <dd className="mt-0.5 text-2xl font-semibold tabular-nums">{value}</dd>
                </div>
            ))}
        </dl>
    );
}

type Dashboard = Schema<'Dashboard'>;

/**
 * The site at a glance, as UNA's dashboard: the server, people, content,
 * storage and queues. It keeps itself current: una-rs pushes it again
 * whenever it changes (`admin.dashboard`).
 */
export default function DashboardPage() {
    const { data, error, loading, reload, setData } = useLoad(() => api.GET('/api/v1/admin/dashboard'));
    useTopic('admin.dashboard', (pushed) => (pushed ? setData(pushed as Dashboard) : void reload()));
    if (error) return <LoadError error={error} />;
    if (loading && !data) return <Loading />;
    if (!data) return null;
    const { server, users, content, storage, queues } = data;
    return (
        <div className="space-y-4">
            <div className="grid gap-4 lg:grid-cols-2">
                <Block title="People">
                    <Figures
                        items={[
                            ['Accounts', number.format(users.accounts)],
                            ['New this week', number.format(users.new_this_week)],
                            ['Online now', number.format(users.online)],
                            ['Active today', number.format(users.active_today)],
                        ]}
                    />
                </Block>
                <Block title="Queues">
                    <Figures
                        items={[
                            ['Jobs waiting', number.format(queues.jobs_waiting)],
                            ['Jobs running', number.format(queues.jobs_running)],
                            ['Jobs that failed', <span key="f" className={queues.jobs_failed ? 'text-danger' : undefined}>{number.format(queues.jobs_failed)}</span>],
                            ['Events waiting', queues.oldest_event_secs ? `${number.format(queues.events_waiting)} · ${queues.oldest_event_secs}s` : number.format(queues.events_waiting)],
                        ]}
                    />
                </Block>
                <Block title="Content">
                    {content.length ? (
                        <ul className="divide-y divide-line">
                            {content.map((c) => (
                                <li key={c.kind} className="flex items-baseline justify-between py-2 text-sm">
                                    <span className="capitalize">{c.kind.replace(/_/g, ' ')}</span>
                                    <span className="font-semibold tabular-nums">{number.format(c.count)}</span>
                                </li>
                            ))}
                        </ul>
                    ) : (
                        <p className="text-sm text-muted">Nothing posted yet.</p>
                    )}
                </Block>
                <Block title="Storage">
                    <Figures
                        items={[
                            ['Uploaded files', bytes(storage.files_bytes)],
                            ['Files', number.format(storage.files)],
                            ['Database', bytes(storage.database_bytes)],
                        ]}
                    />
                </Block>
                <Block title="Server">
                    <dl className="space-y-2 text-sm">
                        {[
                            ['Version', `una-rs ${server.version}`],
                            ['Node', String(server.node_id)],
                            ['Database', server.database],
                            ['Migrations', `${server.migrations}${server.last_migration ? `, last ${formatTime(server.last_migration)}` : ''}`],
                        ].map(([label, value]) => (
                            <div key={label} className="flex justify-between gap-4">
                                <dt className="text-muted">{label}</dt>
                                <dd className="text-right">{value}</dd>
                            </div>
                        ))}
                    </dl>
                </Block>
            </div>
        </div>
    );
}
