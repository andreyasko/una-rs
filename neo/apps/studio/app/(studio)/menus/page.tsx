'use client';

import Link from 'next/link';
import { useRouter } from 'next/navigation';
import { useState } from 'react';
import { LoadError } from '@/components/load-error';
import { Badge, Button, Field, Input, Loading, PageHeader } from '@/components/ui';
import { api } from '@/lib/api';
import { useLoad } from '@/lib/use-load';

export default function MenusList() {
    const router = useRouter();
    const { data, error, loading } = useLoad(() => api.GET('/api/v1/admin/layout/menus'));
    const [name, setName] = useState('');
    // Row menus come first, then the site's menus of links.
    const sorted = [...(data ?? [])].sort((a, b) => (a.kind === b.kind ? a.name.localeCompare(b.name) : a.kind === 'actions' ? -1 : 1));
    const count = (n: number, one: string) => `${n} ${one}${n === 1 ? '' : 's'}`;

    return (
        <>
            <PageHeader title="Menus" description="Clients fetch a menu by name. Items lead to a page, another site or a client action. A menu a list uses for its rows holds the actions each row offers instead." />
            {error ? (
                <LoadError error={error} />
            ) : loading && !data ? (
                <Loading />
            ) : (
                <div className="space-y-4">
                    <ul className="divide-y divide-line rounded-lg border border-line bg-panel">
                        {sorted.map((menu) => (
                            <li key={menu.name}>
                                <Link href={`/menus/${encodeURIComponent(menu.name)}`} className="flex items-center justify-between gap-3 px-4 py-3 hover:bg-bg">
                                    <span className="flex items-center gap-2">
                                        <span className="font-mono text-sm">{menu.name}</span>
                                        {menu.kind === 'actions' && <Badge>Row actions</Badge>}
                                    </span>
                                    <span className="text-sm text-muted">
                                        {menu.kind === 'actions'
                                            ? count(menu.items.length, 'action')
                                            : count(menu.items.reduce((n, i) => n + 1 + (i.children?.length ?? 0), 0), 'item')}
                                    </span>
                                </Link>
                            </li>
                        ))}
                    </ul>
                    <form
                        className="flex items-end gap-2"
                        onSubmit={(e) => {
                            e.preventDefault();
                            if (name) router.push(`/menus/${encodeURIComponent(name)}`);
                        }}
                    >
                        <Field label="New menu" hint="Lowercase letters, digits and underscores.">
                            <Input value={name} onChange={(e) => setName(e.target.value.toLowerCase())} pattern="[a-z0-9_]+" maxLength={48} placeholder="footer" />
                        </Field>
                        <Button type="submit" disabled={!name}>Create</Button>
                    </form>
                </div>
            )}
        </>
    );
}
