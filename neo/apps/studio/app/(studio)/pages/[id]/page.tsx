'use client';

import { useParams, useRouter } from 'next/navigation';
import { useEffect, useRef, useState } from 'react';
import { LoadError } from '@/components/load-error';
import { SchemaForm, type JsonSchema } from '@/components/schema-form';
import { Button, Card, Field, Input, Loading, Notice, PageHeader, Select, Switch, TextLink, parseList } from '@/components/ui';
import { api, fieldErrors, summarize, type Schema } from '@/lib/api';
import { useConfirmed } from '@/lib/confirm';
import { CELLS, LAYOUT_NAMES, type Layout } from '@/lib/layout';
import { useLoad } from '@/lib/use-load';

type BlockInput = Schema<'BlockInput'>;
type BlockType = Schema<'BlockType'>;
type Platform = Schema<'Platform'>;
/** A block being edited, with a key for React that survives reordering. */
type Draft = BlockInput & { key: number };

export default function PageEditor() {
    const { id } = useParams<{ id: string }>();
    const router = useRouter();
    const confirmed = useConfirmed();
    const page = useLoad(() => api.GET('/api/v1/admin/layout/pages/{id}', { params: { path: { id } } }), [id]);
    const types = useLoad(() => api.GET('/api/v1/admin/layout/blocks'));
    const nextKey = useRef(0);

    const [uri, setUri] = useState('');
    const [title, setTitle] = useState('');
    // Kept as loaded: the translated title must survive a save.
    const [titleKey, setTitleKey] = useState<string | null>(null);
    const [layout, setLayout] = useState<Layout>('single');
    const [visibleTo, setVisibleTo] = useState('');
    const [blocks, setBlocks] = useState<Draft[]>([]);
    const [saveError, setSaveError] = useState<unknown>(null);
    const [saved, setSaved] = useState(false);
    const [busy, setBusy] = useState(false);

    useEffect(() => {
        const p = page.data;
        if (!p) return;
        setUri(p.uri);
        setTitle(p.title);
        setTitleKey(p.title_key ?? null);
        setLayout(p.layout);
        setVisibleTo(p.visible_to?.join(', ') ?? '');
        setBlocks(p.blocks.map(({ id: _id, ...block }) => ({ ...block, key: nextKey.current++ })));
    }, [page.data]);

    const typeOf = (kind: string): BlockType | undefined => types.data?.find((t) => t.kind === kind);
    const cells = CELLS[layout];
    const update = (key: number, change: Partial<BlockInput>) => setBlocks((all) => all.map((b) => (b.key === key ? { ...b, ...change } : b)));

    const move = (key: number, step: -1 | 1) =>
        setBlocks((all) => {
            const index = all.findIndex((b) => b.key === key);
            const block = all[index];
            if (!block) return all;
            let other = index + step;
            while (other >= 0 && other < all.length && all[other]?.cell !== block.cell) other += step;
            const target = all[other];
            if (!target) return all;
            const copy = [...all];
            copy[index] = target;
            copy[other] = block;
            return copy;
        });

    const add = (kind: string, cell: string) =>
        setBlocks((all) => [...all, { kind, cell, params: {}, title: '', enabled: true, key: nextKey.current++ }]);

    const save = async () => {
        setBusy(true);
        setSaved(false);
        setSaveError(null);
        const body = {
            uri,
            title,
            title_key: titleKey,
            layout,
            visible_to: parseList(visibleTo) ?? null,
            blocks: blocks.map(({ key: _key, ...block }) => block),
        };
        const result = await confirmed(() => api.PUT('/api/v1/admin/layout/pages/{id}', { params: { path: { id } }, body }));
        setBusy(false);
        if (result.error) setSaveError(result.error);
        else {
            setSaved(true);
            await page.reload();
        }
    };

    const remove = async () => {
        if (!window.confirm(`Delete ${uri}? NEO will show “not found” there.`)) return;
        const result = await confirmed(() => api.DELETE('/api/v1/admin/layout/pages/{id}', { params: { path: { id } } }));
        if (result.error) setSaveError(result.error);
        else router.push('/pages');
    };

    const errors = fieldErrors(saveError);
    const orphaned = blocks.filter((b) => !cells.includes(b.cell));

    if (page.error) return <LoadError error={page.error} />;
    if (!page.data || !types.data) return types.error ? <LoadError error={types.error} /> : <Loading />;

    return (
        <>
            <PageHeader
                title={page.data.uri}
                actions={
                    <>
                        <TextLink href="/pages">All pages</TextLink>
                    </>
                }
            />
            <div className="space-y-6">
                <Card>
                    <div className="grid gap-4 sm:grid-cols-2">
                        <Field label="Path" hint={page.data.system ? 'A system page keeps its path.' : undefined} error={errors.uri}>
                            <Input value={uri} onChange={(e) => setUri(e.target.value)} disabled={page.data.system} />
                        </Field>
                        <Field label="Title" error={errors.title}>
                            <Input value={title} onChange={(e) => setTitle(e.target.value)} />
                        </Field>
                        <Field label="Layout">
                            <Select value={layout} onChange={(e) => setLayout(e.target.value as Layout)}>
                                {Object.entries(LAYOUT_NAMES).map(([value, name]) => (
                                    <option key={value} value={value}>{name}</option>
                                ))}
                            </Select>
                        </Field>
                        <Field label="Visible to" hint="Roles, separated by commas. Empty for everyone." error={errors.visible_to}>
                            <Input value={visibleTo} onChange={(e) => setVisibleTo(e.target.value)} placeholder="Everyone" />
                        </Field>
                    </div>
                </Card>

                {orphaned.length > 0 && (
                    <Notice tone="error">
                        {orphaned.length === 1 ? 'One block is' : `${orphaned.length} blocks are`} in a cell this layout doesn’t have. Move {orphaned.length === 1 ? 'it' : 'them'} before saving.
                    </Notice>
                )}

                <div className={`grid gap-4 ${cells.length === 3 ? 'lg:grid-cols-3' : cells.length === 2 ? 'lg:grid-cols-2' : ''}`}>
                    {cells.map((cell) => (
                        <section key={cell} aria-label={`Cell ${cell}`} className="space-y-3">
                            <h2 className="text-sm font-medium text-muted">{cell}</h2>
                            {blocks
                                .map((block, index) => ({ block, index }))
                                .filter(({ block }) => block.cell === cell)
                                .map(({ block, index }) => (
                                    <BlockCard
                                        key={block.key}
                                        block={block}
                                        type={typeOf(block.kind)}
                                        cells={cells}
                                        errors={errors}
                                        path={`blocks[${index}]`}
                                        onChange={(change) => update(block.key, change)}
                                        onMove={(step) => move(block.key, step)}
                                        onRemove={() => setBlocks((all) => all.filter((b) => b.key !== block.key))}
                                    />
                                ))}
                            <AddBlock types={types.data ?? []} onAdd={(kind) => add(kind, cell)} />
                        </section>
                    ))}
                    {orphaned.map((block) => (
                        <BlockCard
                            key={block.key}
                            block={block}
                            type={typeOf(block.kind)}
                            cells={cells}
                            errors={errors}
                            path={`blocks[${blocks.indexOf(block)}]`}
                            onChange={(change) => update(block.key, change)}
                            onMove={() => {}}
                            onRemove={() => setBlocks((all) => all.filter((b) => b.key !== block.key))}
                        />
                    ))}
                </div>

                {saveError ? <Notice tone="error">{summarize(saveError)}</Notice> : null}
                {saved && <Notice tone="ok">Saved.</Notice>}
                <div className="flex flex-wrap justify-between gap-2">
                    <Button tone="primary" onClick={() => void save()} disabled={busy || orphaned.length > 0}>Save page</Button>
                    {!page.data.system && <Button tone="danger" onClick={() => void remove()}>Delete page</Button>}
                </div>
            </div>
        </>
    );
}

const PLATFORMS: Platform[] = ['web', 'native'];

function BlockCard({ block, type, cells, errors, path, onChange, onMove, onRemove }: {
    block: Draft;
    type?: BlockType;
    cells: string[];
    errors: Record<string, string>;
    path: string;
    onChange: (change: Partial<BlockInput>) => void;
    onMove: (step: -1 | 1) => void;
    onRemove: () => void;
}) {
    const [open, setOpen] = useState(false);
    const platforms = block.platforms ?? PLATFORMS;
    const blockErrors = Object.keys(errors).some((k) => k.startsWith(path));
    return (
        <Card className={`space-y-3 p-3 ${block.enabled === false ? 'opacity-60' : ''} ${blockErrors ? 'border-danger' : ''}`}>
            <div className="flex items-start justify-between gap-2">
                <button type="button" className="min-w-0 text-left" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
                    <div className="truncate text-sm font-medium">{block.title || block.title_key || block.kind}</div>
                    <div className="truncate font-mono text-xs text-muted">{block.kind}</div>
                </button>
                <Switch label="Enabled" checked={block.enabled !== false} onChange={(enabled) => onChange({ enabled })} />
            </div>
            {!type && <Notice tone="error">No module provides this block type now.</Notice>}
            {open && (
                <div className="space-y-4 border-t border-line pt-3">
                    {type && <p className="text-xs text-muted">{type.description}</p>}
                    <Field label="Title" error={errors[`${path}.title`]}>
                        <Input value={block.title ?? ''} onChange={(e) => onChange({ title: e.target.value })} />
                    </Field>
                    <Field label="Visible to" hint="Roles, separated by commas. Empty for everyone.">
                        <Input
                            defaultValue={block.visible_to?.join(', ') ?? ''}
                            placeholder="Everyone"
                            onChange={(e) => onChange({ visible_to: parseList(e.target.value) ?? null })}
                        />
                    </Field>
                    <fieldset className="flex gap-4 text-sm">
                        <legend className="mb-1 text-sm font-medium">Platforms</legend>
                        {PLATFORMS.map((p) => (
                            <label key={p} className="flex items-center gap-2">
                                <input
                                    type="checkbox"
                                    checked={platforms.includes(p)}
                                    onChange={(e) => {
                                        const next = e.target.checked ? [...platforms, p] : platforms.filter((x) => x !== p);
                                        onChange({ platforms: next.length === PLATFORMS.length ? null : next });
                                    }}
                                />
                                {p}
                            </label>
                        ))}
                    </fieldset>
                    {type && (
                        <div>
                            <div className="mb-2 text-sm font-medium">Parameters</div>
                            <SchemaForm
                                schema={type.params as JsonSchema}
                                value={(block.params ?? {}) as Record<string, unknown>}
                                onChange={(params) => onChange({ params })}
                                errors={errors}
                                path={`${path}.params`}
                            />
                        </div>
                    )}
                    {errors[`${path}.params`] && <Notice tone="error">{errors[`${path}.params`]}</Notice>}
                    <div className="flex flex-wrap items-center gap-2">
                        <Button onClick={() => onMove(-1)} aria-label="Move up">↑</Button>
                        <Button onClick={() => onMove(1)} aria-label="Move down">↓</Button>
                        <Select aria-label="Cell" value={block.cell} onChange={(e) => onChange({ cell: e.target.value })} className="w-auto">
                            {[...new Set([...cells, block.cell])].map((c) => (
                                <option key={c} value={c}>{c}</option>
                            ))}
                        </Select>
                        <Button tone="danger" onClick={onRemove} className="ml-auto">Remove</Button>
                    </div>
                </div>
            )}
        </Card>
    );
}

function AddBlock({ types, onAdd }: { types: BlockType[]; onAdd: (kind: string) => void }) {
    const [kind, setKind] = useState('');
    return (
        <div className="flex gap-2">
            <Select aria-label="Block type" value={kind} onChange={(e) => setKind(e.target.value)}>
                <option value="">Add a block…</option>
                {types.map((t) => (
                    <option key={t.kind} value={t.kind}>{t.kind}</option>
                ))}
            </Select>
            <Button
                disabled={!kind}
                onClick={() => {
                    onAdd(kind);
                    setKind('');
                }}
            >
                Add
            </Button>
        </div>
    );
}
