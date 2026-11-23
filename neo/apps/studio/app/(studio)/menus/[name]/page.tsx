'use client';

import { useParams, useRouter } from 'next/navigation';
import { useEffect, useRef, useState } from 'react';
import { LoadError } from '@/components/load-error';
import { Button, Card, Field, Input, Loading, Notice, PageHeader, Select, Switch, TextLink, parseList } from '@/components/ui';
import { api, fieldErrors, summarize, type Schema } from '@/lib/api';
import { useConfirmed } from '@/lib/confirm';
import { useLoad } from '@/lib/use-load';

type Link = Schema<'LinkInput'>;
type Target = Schema<'Target'>;
type Action = Schema<'Action'>;
type Item = Link & { key: number; children: (Link & { key: number })[] };

const ACTIONS: Action[] = ['sign_in', 'sign_up', 'sign_out', 'switch_profile', 'compose', 'studio', 'switch_language'];

export default function MenuEditor() {
    const { name } = useParams<{ name: string }>();
    const router = useRouter();
    const confirmed = useConfirmed();
    const menus = useLoad(() => api.GET('/api/v1/admin/layout/menus'));
    const menu = menus.data?.find((m) => m.name === name);
    const nextKey = useRef(0);
    const [items, setItems] = useState<Item[]>([]);
    const [saveError, setSaveError] = useState<unknown>(null);
    const [saved, setSaved] = useState(false);
    const [busy, setBusy] = useState(false);

    useEffect(() => {
        if (!menus.data) return;
        const key = () => nextKey.current++;
        setItems(
            (menu?.items ?? []).map(({ children, ...item }) => ({
                ...item,
                key: key(),
                children: (children ?? []).map((child) => ({ ...child, key: key() })),
            })),
        );
    }, [menus.data, menu]);

    const blank = (): Link & { key: number } => ({ label: '', target: { type: 'route', path: '' }, enabled: true, key: nextKey.current++ });

    const save = async () => {
        setBusy(true);
        setSaved(false);
        setSaveError(null);
        const strip = ({ key: _key, ...link }: Link & { key: number }): Link => link;
        const body = { items: items.map(({ children, ...item }) => ({ ...strip(item), children: children.map(strip) })) };
        const result = await confirmed(() => api.PUT('/api/v1/admin/layout/menus/{name}', { params: { path: { name } }, body }));
        setBusy(false);
        if (result.error) setSaveError(result.error);
        else {
            setSaved(true);
            await menus.reload();
        }
    };

    const remove = async () => {
        if (!window.confirm(`Delete the ${name} menu? Clients asking for it get “not found”.`)) return;
        const result = await confirmed(() => api.DELETE('/api/v1/admin/layout/menus/{name}', { params: { path: { name } } }));
        if (result.error) setSaveError(result.error);
        else router.push('/menus');
    };

    const swap = <T,>(list: T[], index: number, step: -1 | 1): T[] => {
        const other = index + step;
        if (other < 0 || other >= list.length) return list;
        const copy = [...list];
        [copy[index], copy[other]] = [copy[other]!, copy[index]!];
        return copy;
    };

    const errors = fieldErrors(saveError);

    if (menus.error) return <LoadError error={menus.error} />;
    if (!menus.data) return <Loading />;

    return (
        <>
            <PageHeader title={name} description={menu ? undefined : 'A new menu: it’s created when you save.'} actions={<TextLink href="/menus">All menus</TextLink>} />
            <div className="space-y-3">
                {items.map((item, index) => (
                    <Card key={item.key} className="space-y-3 p-3">
                        <LinkFields
                            link={item}
                            errors={errors}
                            path={`items[${index}]`}
                            onChange={(change) => setItems((all) => all.map((i) => (i.key === item.key ? { ...i, ...change } : i)))}
                            onMove={(step) => setItems((all) => swap(all, index, step))}
                            onRemove={() => setItems((all) => all.filter((i) => i.key !== item.key))}
                        />
                        {item.children.length > 0 && (
                            <ul className="space-y-3 border-l-2 border-line pl-3">
                                {item.children.map((child, childIndex) => {
                                    const setChildren = (children: Item['children']) =>
                                        setItems((all) => all.map((i) => (i.key === item.key ? { ...i, children } : i)));
                                    return (
                                        <li key={child.key}>
                                            <LinkFields
                                                link={child}
                                                errors={errors}
                                                path={`items[${index}].children[${childIndex}]`}
                                                onChange={(change) => setChildren(item.children.map((c) => (c.key === child.key ? { ...c, ...change } : c)))}
                                                onMove={(step) => setChildren(swap(item.children, childIndex, step))}
                                                onRemove={() => setChildren(item.children.filter((c) => c.key !== child.key))}
                                            />
                                        </li>
                                    );
                                })}
                            </ul>
                        )}
                        <Button onClick={() => setItems((all) => all.map((i) => (i.key === item.key ? { ...i, children: [...i.children, blank()] } : i)))}>
                            Add sub-item
                        </Button>
                    </Card>
                ))}
                <Button onClick={() => setItems((all) => [...all, { ...blank(), children: [] }])}>Add item</Button>
            </div>
            <div className="mt-6 space-y-3">
                {saveError ? <Notice tone="error">{summarize(saveError)}</Notice> : null}
                {saved && <Notice tone="ok">Saved.</Notice>}
                <div className="flex flex-wrap justify-between gap-2">
                    <Button tone="primary" onClick={() => void save()} disabled={busy}>Save menu</Button>
                    {menu && <Button tone="danger" onClick={() => void remove()}>Delete menu</Button>}
                </div>
            </div>
        </>
    );
}

function LinkFields({ link, errors, path, onChange, onMove, onRemove }: {
    link: Link;
    errors: Record<string, string>;
    path: string;
    onChange: (change: Partial<Link>) => void;
    onMove: (step: -1 | 1) => void;
    onRemove: () => void;
}) {
    const target = link.target;
    const setTarget = (next: Target) => onChange({ target: next });
    return (
        <div className="space-y-3">
            <div className="grid gap-3 sm:grid-cols-[1fr_9rem_1fr]">
                <Field label="Label" error={errors[`${path}.label`]}>
                    <Input value={link.label} onChange={(e) => onChange({ label: e.target.value })} />
                </Field>
                <Field label="Leads to">
                    <Select
                        value={target.type}
                        onChange={(e) => {
                            const type = e.target.value as Target['type'];
                            setTarget(
                                type === 'route' ? { type, path: '' }
                                    : type === 'url' ? { type, href: 'https://' }
                                    : type === 'action' ? { type, action: 'sign_in' }
                                    // A link menu offers no row actions; those live in action menus.
                                    : { type: type as Exclude<Target['type'], 'route' | 'url' | 'action' | 'row_action'> },
                            );
                        }}
                    >
                        <option value="route">A page</option>
                        <option value="url">Another site</option>
                        <option value="action">An action</option>
                        <option value="text">Text, no link</option>
                        <option value="copyright">The copyright line</option>
                        <option value="powered_by">The UNA logo</option>
                    </Select>
                </Field>
                {target.type === 'copyright' && (
                    <p className="self-end pb-2 text-xs text-muted">“© {'{year}'} {'{owner}'}. All rights reserved.”, with this year and the site’s name.</p>
                )}
                {target.type === 'powered_by' && (
                    <p className="self-end pb-2 text-xs text-muted">The UNA logo, linking to unacms.com. The label is its name for screen readers.</p>
                )}
                {target.type === 'route' && (
                    <Field label="Path" error={errors[`${path}.target`] ?? errors[`${path}.target.path`]}>
                        <Input value={target.path} onChange={(e) => setTarget({ ...target, path: e.target.value })} placeholder="/posts" />
                    </Field>
                )}
                {target.type === 'url' && (
                    <Field label="Address" error={errors[`${path}.target`] ?? errors[`${path}.target.href`]}>
                        <Input type="url" value={target.href} onChange={(e) => setTarget({ ...target, href: e.target.value })} />
                    </Field>
                )}
                {target.type === 'action' && (
                    <Field label="Action">
                        <Select value={target.action} onChange={(e) => setTarget({ ...target, action: e.target.value as Action })} aria-describedby={target.action === 'switch_language' ? `${path}-languages` : undefined}>
                            {ACTIONS.map((a) => (
                                <option key={a} value={a}>{a}</option>
                            ))}
                        </Select>
                        {target.action === 'switch_language' && (
                            <p id={`${path}-languages`} className="mt-1 text-xs text-muted">Shown while the site serves two or more languages.</p>
                        )}
                    </Field>
                )}
            </div>
            <div className="grid gap-3 sm:grid-cols-[9rem_1fr_auto]">
                <Field label="Icon" error={errors[`${path}.icon`]}>
                    <Input value={link.icon ?? ''} onChange={(e) => onChange({ icon: e.target.value || null })} placeholder="house" />
                </Field>
                <Field label="Visible to" hint="Roles, separated by commas." error={errors[`${path}.visible_to`]}>
                    <Input defaultValue={link.visible_to?.join(', ') ?? ''} placeholder="Everyone" onChange={(e) => onChange({ visible_to: parseList(e.target.value) ?? null })} />
                </Field>
                <div className="flex items-end gap-2 pb-0.5">
                    <Switch label="Enabled" checked={link.enabled !== false} onChange={(enabled) => onChange({ enabled })} />
                    <Button onClick={() => onMove(-1)} aria-label="Move up">↑</Button>
                    <Button onClick={() => onMove(1)} aria-label="Move down">↓</Button>
                    <Button tone="danger" onClick={onRemove}>Remove</Button>
                </div>
            </div>
        </div>
    );
}
