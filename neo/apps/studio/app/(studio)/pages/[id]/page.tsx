'use client';

import { useParams, useRouter } from 'next/navigation';
import { useEffect, useRef, useState } from 'react';
import { LoadError } from '@/components/load-error';
import { SchemaForm, type JsonSchema } from '@/components/schema-form';
import { AddBlockDialog } from '@/components/add-block-dialog';
import { PagePreview } from '@/components/page-preview';
import { DesignEditor } from '@/components/design-editor';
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
    const [selectedKey, setSelectedKey] = useState<number | null>(null);
    const [adding, setAdding] = useState<string | null>(null);
    const [previewPath, setPreviewPath] = useState('');
    const dragKey = useRef<number | null>(null);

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

    // An item page (`/posts/{id}`) previews the site's newest item, if there is one.
    useEffect(() => {
        const match = /^\/([a-z-]+)\/\{[a-z_]+\}(\/[a-z-]+)?$/.exec(page.data?.uri ?? '');
        if (!match) return;
        let live = true;
        void fetch(`/api/v1/${match[1]}?limit=1`, { credentials: 'same-origin' })
            .then((r) => (r.ok ? r.json() : null))
            .then((body: { items?: { id?: string }[] } | null) => {
                const id = body?.items?.[0]?.id;
                if (live && id) setPreviewPath(`/${match[1]}/${id}${match[2] ?? ''}`);
            })
            .catch(() => {});
        return () => {
            live = false;
        };
    }, [page.data?.uri]);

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

    const add = (kind: string, cell: string) => {
        const key = nextKey.current++;
        setBlocks((all) => [...all, { kind, cell, params: {}, title: '', enabled: true, key }]);
        setSelectedKey(key);
    };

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
    const selectedIndex = blocks.findIndex((b) => b.key === selectedKey);

    /** Moves the dragged block before `target`, or to the end of `cell`. */
    const drop = (cell: string, target?: number) => {
        const key = dragKey.current;
        dragKey.current = null;
        if (key == null || key === target) return;
        setBlocks((all) => {
            const moving = all.find((b) => b.key === key);
            if (!moving) return all;
            const rest = all.filter((b) => b.key !== key);
            const placed = { ...moving, cell };
            const at = target == null ? -1 : rest.findIndex((b) => b.key === target);
            if (at < 0) {
                const lastInCell = rest.map((b) => b.cell).lastIndexOf(cell);
                return [...rest.slice(0, lastInCell + 1), placed, ...rest.slice(lastInCell + 1)];
            }
            return [...rest.slice(0, at), placed, ...rest.slice(at)];
        });
    };

    if (page.error) return <LoadError error={page.error} />;
    if (!page.data || !types.data) return types.error ? <LoadError error={types.error} /> : <Loading />;

    const draftPage = {
        uri,
        title,
        title_key: titleKey,
        layout,
        visible_to: parseList(visibleTo) ?? null,
        blocks: blocks.map(({ key: _key, ...block }) => block),
    };
    const patterned = uri.includes('{');

    return (
        <>
            <PageHeader
                title={page.data.uri}
                description={page.data.system ? 'A page every site has: it can be edited, but not deleted or moved.' : undefined}
                actions={
                    <>
                        <TextLink href="/pages">All pages</TextLink>
                        {!page.data.system && <Button tone="danger" onClick={() => void remove()}>Delete</Button>}
                        <Button tone="primary" onClick={() => void save()} disabled={busy || orphaned.length > 0}>Save page</Button>
                    </>
                }
            />
            {saveError ? <div className="mb-3"><Notice tone="error">{summarize(saveError)}</Notice></div> : null}
            {saved && <div className="mb-3"><Notice tone="ok">Saved.</Notice></div>}
            <Card className="mb-3">
                <div className="grid gap-4 md:grid-cols-[1fr_1fr_1fr]">
                    <Field label="Path" hint={page.data.system ? 'A system page keeps its path.' : 'Segments like {id} fill block parameters.'} error={errors.uri}>
                        <Input value={uri} onChange={(e) => setUri(e.target.value)} disabled={page.data.system} />
                    </Field>
                    <Field label="Title" error={errors.title}>
                        <Input value={title} onChange={(e) => setTitle(e.target.value)} placeholder={titleKey ? `Translated (${titleKey})` : ''} />
                    </Field>
                    <Field label="Visible to" hint="Roles, separated by commas. Empty for everyone." error={errors.visible_to}>
                        <Input value={visibleTo} onChange={(e) => setVisibleTo(e.target.value)} placeholder="Everyone" />
                    </Field>
                </div>
                <div className="mt-4">
                    <span className="text-sm text-gray-700 dark:text-gray-300">Layout</span>
                    <div role="radiogroup" aria-label="Layout" className="mt-[5px] grid grid-cols-[repeat(auto-fill,minmax(6.5rem,1fr))] gap-2">
                        {(Object.keys(LAYOUT_NAMES) as Layout[]).map((value) => (
                            <button
                                key={value}
                                type="button"
                                role="radio"
                                aria-checked={layout === value}
                                onClick={() => setLayout(value)}
                                className={`rounded-2xl bg-black/5 p-2 text-center text-xs focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent dark:bg-white/5 ${
                                    layout === value ? 'shadow-[inset_0_0_0_2px_var(--accent)]' : ''
                                }`}
                            >
                                <LayoutPicture layout={value} />
                                <span className="mt-1 block">{LAYOUT_NAMES[value]}</span>
                            </button>
                        ))}
                    </div>
                </div>
            </Card>

            {orphaned.length > 0 && (
                <div className="mb-3">
                    <Notice tone="error">
                        {orphaned.length === 1 ? 'One block is' : `${orphaned.length} blocks are`} in a cell this layout doesn’t have. Drag {orphaned.length === 1 ? 'it' : 'them'} into a cell before saving.
                    </Notice>
                </div>
            )}

            <div className="grid gap-3 xl:grid-cols-[minmax(20rem,26rem)_1fr]">
                {/* Structure: cells and their blocks, dragged between cells; a selected block opens its settings. */}
                <section aria-label="Blocks" className="space-y-3">
                    {[...cells, ...new Set(orphaned.map((b) => b.cell))].map((cell) => (
                        <div
                            key={cell}
                            aria-label={`Cell ${cell}`}
                            onDragOver={(e) => e.preventDefault()}
                            onDrop={(e) => {
                                e.preventDefault();
                                drop(cell);
                            }}
                            className={`space-y-2 rounded-lg border border-dashed p-3 ${cells.includes(cell) ? 'border-black/20 bg-white dark:border-white/20 dark:bg-gray-900' : 'border-danger bg-red-50 dark:bg-red-500/10'}`}
                        >
                            <div className="flex items-center justify-between">
                                <h2 className="text-xs font-medium tracking-wide text-muted uppercase">{cell}</h2>
                                {cells.includes(cell) && (
                                    <Button size="mini" onClick={() => setAdding(cell)}>Add a block</Button>
                                )}
                            </div>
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
                                        selected={block.key === selectedKey}
                                        onSelect={() => setSelectedKey(block.key === selectedKey ? null : block.key)}
                                        onDragStart={() => (dragKey.current = block.key)}
                                        onDropHere={() => drop(cell, block.key)}
                                        onChange={(change) => update(block.key, change)}
                                        onMove={(step) => move(block.key, step)}
                                        onRemove={() => setBlocks((all) => all.filter((b) => b.key !== block.key))}
                                    />
                                ))}
                            {!blocks.some((b) => b.cell === cell) && <p className="py-3 text-center text-xs text-muted">Drop a block here, or add one.</p>}
                        </div>
                    ))}
                </section>

                {/* What it looks like, live. */}
                <section aria-label="Preview" className="glass flex min-h-[40rem] flex-col gap-3 rounded-3xl p-4 xl:sticky xl:top-[5.75rem] xl:h-[calc(100vh-6.5rem)]">
                    {patterned && (
                        <Field label="Preview at" hint="A path the pattern matches, to show a real item. Without one, blocks show samples.">
                            <Input value={previewPath} onChange={(e) => setPreviewPath(e.target.value)} placeholder={uri} />
                        </Field>
                    )}
                    <PagePreview
                        page={draftPage}
                        path={patterned ? (previewPath.trim() || null) : uri}
                        selected={selectedIndex >= 0 ? selectedIndex : null}
                        onPick={(index) => {
                            const block = index == null ? undefined : blocks[index];
                            if (block) setSelectedKey(block.key);
                        }}
                    />
                </section>
            </div>

            {adding && (
                <AddBlockDialog
                    types={types.data ?? []}
                    cell={adding}
                    onClose={() => setAdding(null)}
                    onAdd={(kind) => {
                        add(kind, adding);
                        setAdding(null);
                    }}
                />
            )}
        </>
    );
}

/** A small picture of a layout's columns, as UNA's layout picker shows them. */
function LayoutPicture({ layout }: { layout: Layout }) {
    const cols: Record<Layout, number[]> = {
        single: [1],
        sidebar_right: [2, 1],
        sidebar_left: [1, 2],
        three_columns: [1, 2, 1],
    };
    return (
        <span aria-hidden="true" className="flex h-[3.25rem] gap-1 rounded-lg bg-white p-1.5 dark:bg-black">
            {cols[layout].map((grow, i) => (
                <span key={i} className="rounded-[3px] bg-black/15 dark:bg-white/20" style={{ flexGrow: grow }} />
            ))}
        </span>
    );
}

const PLATFORMS: Platform[] = ['web', 'native'];

/**
 * A block in the structure, as UNA's builder draws one: an icon tile (the
 * drag handle), its title and type. Selected, it opens its settings.
 */
function BlockCard({ block, type, cells, errors, path, selected, onSelect, onDragStart, onDropHere, onChange, onMove, onRemove }: {
    block: Draft;
    type?: BlockType;
    cells: string[];
    errors: Record<string, string>;
    path: string;
    selected: boolean;
    onSelect: () => void;
    onDragStart: () => void;
    onDropHere: () => void;
    onChange: (change: Partial<BlockInput>) => void;
    onMove: (step: -1 | 1) => void;
    onRemove: () => void;
}) {
    const platforms = block.platforms ?? PLATFORMS;
    const blockErrors = Object.keys(errors).some((k) => k.startsWith(path));
    // Its own title, or what its type shows (titles from the catalog are keys here).
    const name = block.title || type?.description || block.title_key || block.kind;
    return (
        <div
            draggable
            onDragStart={(e) => {
                e.dataTransfer.effectAllowed = 'move';
                onDragStart();
            }}
            onDragOver={(e) => e.preventDefault()}
            onDrop={(e) => {
                e.preventDefault();
                e.stopPropagation();
                onDropHere();
            }}
            className={`rounded-2xl border bg-white p-2.5 shadow-[0_1px_2px_rgba(0,0,0,0.05)] dark:bg-black ${
                selected ? 'border-blue-500 ring-2 ring-blue-500/30' : blockErrors ? 'border-danger' : 'border-gray-200 dark:border-gray-800'
            } ${block.enabled === false ? 'opacity-50' : ''}`}
        >
            <div className="flex items-center gap-3">
                <span title="Drag to move" className="flex size-10 shrink-0 cursor-grab items-center justify-center rounded-lg bg-[#323c46] text-xs font-semibold text-white uppercase active:cursor-grabbing">
                    {block.kind.split('.')[1]?.slice(0, 2) ?? '?'}
                </span>
                <button type="button" className="min-w-0 flex-1 text-left" aria-expanded={selected} onClick={onSelect}>
                    <span className="block truncate text-sm leading-5 font-semibold tracking-[-0.4px] text-gray-900 dark:text-white">{name}</span>
                    <span className="block truncate text-xs text-gray-500 dark:text-gray-400">
                        {block.kind}
                        {block.visible_to?.length ? ` • Visible for ${block.visible_to.join(', ')}` : ''}
                        {block.platforms?.length === 1 ? ` • ${block.platforms[0]} only` : ''}
                    </span>
                </button>
                <Switch label="Enabled" checked={block.enabled !== false} onChange={(enabled) => onChange({ enabled })} />
            </div>
            {!type && <div className="mt-2"><Notice tone="error">No module provides this block type now.</Notice></div>}
            {selected && (
                <div className="mt-3 space-y-4 border-t border-black/10 pt-3 dark:border-white/10">
                    {type && <p className="text-xs text-gray-600 dark:text-gray-400">{type.description}</p>}
                    <Field label="Title" error={errors[`${path}.title`]}>
                        <Input value={block.title ?? ''} onChange={(e) => onChange({ title: e.target.value })} placeholder={block.title_key ?? ''} />
                    </Field>
                    <Field label="Description" hint="A line under the title." error={errors[`${path}.description`]}>
                        <Input
                            value={block.description ?? ''}
                            maxLength={300}
                            onChange={(e) => onChange({ description: e.target.value })}
                            placeholder={block.description_key ? `Translated (${block.description_key})` : ''}
                        />
                    </Field>
                    <div className="grid gap-3 sm:grid-cols-2">
                        <Field label="Title icon" hint="A small icon before the title, on its line. A Lucide name." error={errors[`${path}.icon`]}>
                            <Input value={block.icon ?? ''} onChange={(e) => onChange({ icon: e.target.value.trim() || null })} placeholder="user-round-key" />
                        </Field>
                        <Field label="Header icon" hint="A larger icon in a tile before the title and the description." error={errors[`${path}.header_icon`]}>
                            <Input value={block.header_icon ?? ''} onChange={(e) => onChange({ header_icon: e.target.value.trim() || null })} placeholder="rocket" />
                        </Field>
                    </div>
                    <Field label="Visible to" hint="Roles, separated by commas. Empty for everyone.">
                        <Input
                            defaultValue={block.visible_to?.join(', ') ?? ''}
                            placeholder="Everyone"
                            onChange={(e) => onChange({ visible_to: parseList(e.target.value) ?? null })}
                        />
                    </Field>
                    <fieldset className="flex gap-4 text-sm">
                        <legend className="mb-1 text-sm text-gray-700 dark:text-gray-300">Platforms</legend>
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
                    <DesignEditor design={block.design ?? undefined} onChange={(design) => onChange({ design })} />
                    {type && (
                        <SchemaForm
                            schema={type.params as JsonSchema}
                            value={(block.params ?? {}) as Record<string, unknown>}
                            onChange={(params) => onChange({ params })}
                            errors={errors}
                            path={`${path}.params`}
                        />
                    )}
                    {errors[`${path}.params`] && <Notice tone="error">{errors[`${path}.params`]}</Notice>}
                    <div className="flex flex-wrap items-center gap-2">
                        <Button size="mini" onClick={() => onMove(-1)} aria-label="Move up">Up</Button>
                        <Button size="mini" onClick={() => onMove(1)} aria-label="Move down">Down</Button>
                        <Select aria-label="Cell" value={block.cell} onChange={(e) => onChange({ cell: e.target.value })} className="!h-7 w-auto !text-xs">
                            {[...new Set([...cells, block.cell])].map((c) => (
                                <option key={c} value={c}>{c}</option>
                            ))}
                        </Select>
                        <Button size="mini" tone="danger" onClick={onRemove} className="ml-auto">Remove</Button>
                    </div>
                </div>
            )}
        </div>
    );
}
