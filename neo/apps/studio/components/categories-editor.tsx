'use client';

import { useState } from 'react';
import { api, fieldErrors, problemOf, summarize, type Schema } from '@/lib/api';
import { useConfirmed } from '@/lib/confirm';
import { useLoad } from '@/lib/use-load';
import { LoadError } from './load-error';
import { Button, Card, Field, Input, Loading, Notice, Select, parseList } from './ui';

/** Posts have flat categories; discussions have a tree with role limits. */
export type CategoryModule = 'posts' | 'discussions';

type Category = {
    id: string;
    slug: string;
    name: string;
    parent_id?: string | null;
    description?: string;
    visible_to?: string[] | null;
    position?: number;
    icon?: string | null;
};

/** The Lucide icons the web app draws for a category (web/src/cards/glyphs.tsx, CATEGORY_GLYPHS); others show a folder. */
const CATEGORY_ICONS = ['folder', 'layout-grid', 'megaphone', 'messages-square', 'sparkles', 'palette', 'code-xml', 'smartphone', 'calendar', 'circle-question-mark', 'star', 'shield-check', 'trending-up', 'coffee', 'wrench', 'book-open', 'flame', 'hash', 'users'];

type Draft = { slug: string; name: string; position: string; parent_id: string; description: string; visible_to: string; icon: string };

const EMPTY: Draft = { slug: '', name: '', position: '0', parent_id: '', description: '', visible_to: '', icon: '' };

function draftOf(c: Category): Draft {
    return {
        slug: c.slug,
        name: c.name,
        position: String(c.position ?? 0),
        parent_id: c.parent_id ?? '',
        description: c.description ?? '',
        visible_to: c.visible_to?.join(', ') ?? '',
        icon: c.icon ?? '',
    };
}

/** The lists for whoever may change them: every category, those limited to roles the viewer lacks too, with its position. */
function load(module: CategoryModule): Promise<{ data?: Category[]; error?: unknown }> {
    return module === 'posts' ? api.GET('/api/v1/admin/posts/categories') : api.GET('/api/v1/admin/discussions/categories');
}

function save(module: CategoryModule, id: string | null, d: Draft): Promise<{ error?: unknown }> {
    if (module === 'posts') {
        const body: Schema<'PostCategoryInput'> = { slug: d.slug, name: d.name, position: Number(d.position) || 0 };
        return id
            ? api.PUT('/api/v1/admin/posts/categories/{id}', { params: { path: { id } }, body })
            : api.POST('/api/v1/admin/posts/categories', { body });
    }
    const body: Schema<'DiscussionCategoryInput'> = {
        slug: d.slug,
        name: d.name,
        position: Number(d.position) || 0,
        description: d.description,
        parent_id: d.parent_id || null,
        visible_to: parseList(d.visible_to) ?? null,
        icon: d.icon || null,
    };
    return id
        ? api.PUT('/api/v1/admin/discussions/categories/{id}', { params: { path: { id } }, body })
        : api.POST('/api/v1/admin/discussions/categories', { body });
}

function remove(module: CategoryModule, id: string, moveTo: string): Promise<{ error?: unknown }> {
    return module === 'posts'
        ? api.DELETE('/api/v1/admin/posts/categories/{id}', { params: { path: { id } } })
        : api.DELETE('/api/v1/admin/discussions/categories/{id}', { params: { path: { id }, query: { move_to: moveTo || undefined } } });
}

function depthOf(c: Category, all: Category[]): number {
    let depth = 0;
    let parent = c.parent_id;
    while (parent && depth < 8) {
        depth++;
        parent = all.find((p) => p.id === parent)?.parent_id;
    }
    return depth;
}

export function CategoriesEditor({ module }: { module: CategoryModule }) {
    const confirmed = useConfirmed();
    const { data, error, loading, reload } = useLoad<Category[]>(() => load(module), [module]);
    const [editing, setEditing] = useState<string | null>(null);
    const [adding, setAdding] = useState(false);
    const [actionError, setActionError] = useState<unknown>(null);
    const tree = module === 'discussions';

    const submit = async (id: string | null, draft: Draft) => {
        setActionError(null);
        const result = await confirmed(() => save(module, id, draft));
        if (result.error) {
            setActionError(result.error);
            return false;
        }
        setEditing(null);
        setAdding(false);
        await reload();
        return true;
    };

    const del = async (category: Category, moveTo: string) => {
        setActionError(null);
        const result = await confirmed(() => remove(module, category.id, moveTo));
        if (result.error) {
            const code = problemOf(result.error)?.code;
            setActionError(
                code === 'category_not_empty'
                    ? { detail: `“${category.name}” has discussions. Choose a category to move them to, then delete it.` }
                    : code === 'has_subcategories'
                        ? { detail: `Move or delete the categories inside “${category.name}” first.` }
                        : result.error,
            );
            return;
        }
        setEditing(null);
        await reload();
    };

    if (error) return <LoadError error={error} />;
    if (loading && !data) return <Loading />;
    const all = data ?? [];

    return (
        <div className="space-y-4">
            {actionError ? <Notice tone="error">{summarize(actionError)}</Notice> : null}
            {all.length === 0 && !adding && <p className="text-sm text-muted">No categories yet.</p>}
            {all.length > 0 && (
                <ul className="divide-y divide-line rounded-lg border border-line bg-panel">
                    {all.map((category) => (
                        <li key={category.id} className="px-4 py-3" style={tree ? { paddingLeft: 16 + depthOf(category, all) * 20 } : undefined}>
                            {editing === category.id ? (
                                <CategoryForm
                                    tree={tree}
                                    initial={draftOf(category)}
                                    others={all.filter((c) => c.id !== category.id)}
                                    errors={fieldErrors(actionError)}
                                    onCancel={() => setEditing(null)}
                                    onSubmit={(d) => submit(category.id, d)}
                                    onDelete={(moveTo) => del(category, moveTo)}
                                />
                            ) : (
                                <div className="flex flex-wrap items-center justify-between gap-3">
                                    <div className="min-w-0">
                                        <div className="font-medium">{category.name}</div>
                                        <div className="font-mono text-xs text-muted">
                                            {category.slug}
                                            {category.visible_to && ` · ${category.visible_to.length ? category.visible_to.join(', ') : 'staff only'}`}
                                        </div>
                                    </div>
                                    <Button onClick={() => { setAdding(false); setEditing(category.id); }}>Edit</Button>
                                </div>
                            )}
                        </li>
                    ))}
                </ul>
            )}
            {adding ? (
                <Card>
                    <CategoryForm tree={tree} initial={EMPTY} others={all} errors={fieldErrors(actionError)} onCancel={() => setAdding(false)} onSubmit={(d) => submit(null, d)} />
                </Card>
            ) : (
                <Button tone="primary" onClick={() => { setEditing(null); setAdding(true); }}>New category</Button>
            )}
        </div>
    );
}

function CategoryForm({ tree, initial, others, errors, onCancel, onSubmit, onDelete }: {
    tree: boolean;
    initial: Draft;
    others: Category[];
    errors: Record<string, string>;
    onCancel: () => void;
    onSubmit: (draft: Draft) => Promise<boolean>;
    onDelete?: (moveTo: string) => Promise<void>;
}) {
    const [draft, setDraft] = useState(initial);
    const [moveTo, setMoveTo] = useState('');
    const [busy, setBusy] = useState(false);
    const set = (change: Partial<Draft>) => setDraft((d) => ({ ...d, ...change }));

    return (
        <form
            className="space-y-4"
            onSubmit={async (e) => {
                e.preventDefault();
                setBusy(true);
                await onSubmit(draft);
                setBusy(false);
            }}
        >
            <div className="grid gap-3 sm:grid-cols-[1fr_1fr_6rem]">
                <Field label="Name" error={errors.name}>
                    <Input value={draft.name} onChange={(e) => set({ name: e.target.value })} required autoFocus />
                </Field>
                <Field label="Slug" hint="Lowercase letters, digits and dashes." error={errors.slug}>
                    <Input value={draft.slug} onChange={(e) => set({ slug: e.target.value.toLowerCase() })} maxLength={48} required />
                </Field>
                <Field label="Position" error={errors.position}>
                    <Input type="number" step={1} value={draft.position} onChange={(e) => set({ position: e.target.value })} />
                </Field>
            </div>
            {tree && (
                <>
                    <div className="grid gap-3 sm:grid-cols-[1fr_12rem]">
                        <Field label="Description" error={errors.description}>
                            <Input value={draft.description} onChange={(e) => set({ description: e.target.value })} />
                        </Field>
                        <Field label="Icon" hint="Shown beside its name in lists." error={errors.icon}>
                            <Select value={draft.icon} onChange={(e) => set({ icon: e.target.value })}>
                                <option value="">None</option>
                                {/* One set by an import or the API that isn't in the list stays chosen. */}
                                {draft.icon && !CATEGORY_ICONS.includes(draft.icon) && <option value={draft.icon}>{draft.icon}</option>}
                                {CATEGORY_ICONS.map((i) => (
                                    <option key={i} value={i}>{i}</option>
                                ))}
                            </Select>
                        </Field>
                    </div>
                    <div className="grid gap-3 sm:grid-cols-2">
                        <Field label="Inside" error={errors.parent_id}>
                            <Select value={draft.parent_id} onChange={(e) => set({ parent_id: e.target.value })}>
                                <option value="">Top level</option>
                                {others.map((c) => (
                                    <option key={c.id} value={c.id}>{c.name}</option>
                                ))}
                            </Select>
                        </Field>
                        <Field label="Visible to" hint="Roles, separated by commas. Empty for everyone." error={errors.visible_to}>
                            <Input value={draft.visible_to} onChange={(e) => set({ visible_to: e.target.value })} placeholder="Everyone" />
                        </Field>
                    </div>
                </>
            )}
            <div className="flex flex-wrap items-end gap-2">
                <Button type="submit" tone="primary" disabled={busy}>Save</Button>
                <Button type="button" onClick={onCancel}>Cancel</Button>
                {onDelete && (
                    <div className="ml-auto flex flex-wrap items-end gap-2">
                        {tree && (
                            <Select aria-label="Move its discussions to" value={moveTo} onChange={(e) => setMoveTo(e.target.value)} className="w-auto">
                                <option value="">Move its discussions to…</option>
                                {others.map((c) => (
                                    <option key={c.id} value={c.id}>{c.name}</option>
                                ))}
                            </Select>
                        )}
                        <Button
                            type="button"
                            tone="danger"
                            disabled={busy}
                            onClick={async () => {
                                if (!tree && !window.confirm(`Delete “${initial.name}”? Its posts stay, without a category.`)) return;
                                setBusy(true);
                                await onDelete(moveTo);
                                setBusy(false);
                            }}
                        >
                            Delete
                        </Button>
                    </div>
                )}
            </div>
        </form>
    );
}
