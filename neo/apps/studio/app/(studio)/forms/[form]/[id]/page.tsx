'use client';

import { useParams, useRouter } from 'next/navigation';
import { useEffect, useRef, useState } from 'react';
import { LoadError } from '@/components/load-error';
import { Button, Card, Field, Input, Loading, Notice, PageHeader, Select, Switch, TextLink, Textarea } from '@/components/ui';
import { api, fieldErrors, problemOf } from '@/lib/api';
import { useConfirmed } from '@/lib/confirm';
import {
    AUDIENCES,
    CHOICE_TYPES,
    DISPLAYS,
    FORMS,
    TYPES,
    UNIQUE_TYPES,
    isForm,
    problemText,
    rulesFor,
    rulesOf,
    typeTitle,
    type AdminField,
    type FieldAudience,
    type FieldDisplay,
    type FieldRules,
    type FieldType,
} from '@/lib/fields';
import { useLoad } from '@/lib/use-load';

/** What the editor holds; numbers as typed until they are sent. */
type Draft = {
    name: string;
    type: FieldType;
    list: string;
    rules: Record<string, string | boolean>;
    required: boolean;
    unique: boolean;
    displays: FieldDisplay[];
    visibleTo: string[];
    audienceDefault: FieldAudience;
    audienceChoosable: boolean;
    searchable: boolean;
    labels: Record<string, string>;
    help: Record<string, string>;
};

const EMPTY: Draft = {
    name: '',
    type: 'text',
    list: '',
    rules: {},
    required: false,
    unique: false,
    displays: ['signup', 'edit', 'info'],
    visibleTo: [],
    audienceDefault: 'public',
    audienceChoosable: false,
    searchable: false,
    labels: {},
    help: {},
};

function draftOf(field: AdminField): Draft {
    const rules: Record<string, string | boolean> = {};
    for (const [key, value] of Object.entries(field.rules)) {
        if (value === null || value === undefined) continue;
        rules[key] = typeof value === 'boolean' ? value : String(value);
    }
    return {
        name: field.name,
        type: field.type,
        list: field.list ?? '',
        rules,
        required: field.required,
        unique: field.unique,
        displays: field.displays,
        visibleTo: field.visible_to,
        audienceDefault: field.audience_default,
        audienceChoosable: field.audience_choosable,
        searchable: field.searchable,
        labels: { ...field.labels },
        help: { ...field.help },
    };
}

/** The typed rules the draft's type takes. */
function rulesToSend(draft: Draft): FieldRules {
    const out: Record<string, unknown> = {};
    for (const [key, value] of Object.entries(draft.rules)) {
        if (typeof value === 'boolean') out[key] = value || undefined;
        else if (key === 'pattern') out[key] = value || undefined;
        else if (value.trim() !== '') out[key] = Number(value);
    }
    return rulesOf(draft.type, out as FieldRules);
}

/** Label changes for a PATCH: what changed, `null` where it was cleared. */
function labelChanges(before: Record<string, string>, after: Record<string, string>, locales: string[]) {
    const out: Record<string, string | null> = {};
    for (const locale of locales) {
        const was = before[locale] ?? '';
        const now = (after[locale] ?? '').trim();
        if (now !== was) out[locale] = now === '' ? null : now;
    }
    return Object.keys(out).length ? out : undefined;
}

const RULES: Record<string, { label: string; hint?: string; kind: 'number' | 'text' | 'switch' }> = {
    min_length: { label: 'Shortest', hint: 'Characters.', kind: 'number' },
    max_length: { label: 'Longest', hint: 'Characters, at most 2,000.', kind: 'number' },
    pattern: { label: 'Pattern', hint: 'A regular expression the whole value must match, such as [0-9]{5}.', kind: 'text' },
    min: { label: 'Smallest', kind: 'number' },
    max: { label: 'Largest', kind: 'number' },
    integer: { label: 'Whole numbers only', kind: 'switch' },
    min_age: { label: 'Youngest age', hint: 'In whole years, from the date given.', kind: 'number' },
    max_age: { label: 'Oldest age', kind: 'number' },
    min_choices: { label: 'Fewest choices', kind: 'number' },
    max_choices: { label: 'Most choices', hint: 'At most 200.', kind: 'number' },
};

/**
 * One field, as UNA's Studio field editor: its type (only related types once
 * made), list, rules, where it shows, who sees it, and its words in every
 * language the site has.
 */
export default function FieldEditor() {
    const params = useParams<{ form: string; id: string }>();
    const form = isForm(params.form) ? params.form : 'person';
    const isNew = params.id === 'new';
    const router = useRouter();
    const confirmed = useConfirmed();
    const fields = useLoad(() => api.GET('/api/v1/admin/fields', { params: { query: { form } } }), [form]);
    const lists = useLoad(() => api.GET('/api/v1/admin/fields/lists'));
    const roles = useLoad(() => api.GET('/api/v1/admin/roles'));
    const field = fields.data?.fields.find((f) => f.id === params.id);
    const locales = fields.data?.locales ?? ['en'];

    const [draft, setDraft] = useState<Draft>(EMPTY);
    const [saveError, setSaveError] = useState<unknown>(null);
    const [saved, setSaved] = useState(false);
    const [busy, setBusy] = useState(false);
    const notice = useRef<HTMLDivElement>(null);

    useEffect(() => {
        if (field) setDraft(draftOf(field));
    }, [field]);

    // A refusal shows above the form; bring it into view from the buttons below.
    useEffect(() => {
        if (saveError) notice.current?.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
    }, [saveError]);

    const set = (change: Partial<Draft>) => {
        setDraft((d) => ({ ...d, ...change }));
        setSaved(false);
    };
    const errors = fieldErrors(saveError);
    const code = problemOf(saveError)?.code;
    if (code === 'field_name_taken' || code === 'field_name_in_other_form') errors.name = problemText(saveError);
    const formTitle = FORMS.find((f) => f.id === form)?.title ?? 'Fields';

    if (fields.error) return <LoadError error={fields.error} />;
    if (!fields.data) return <Loading />;
    if (!isNew && !field) {
        return (
            <>
                <PageHeader title="Field not found" />
                <p className="text-sm">
                    It may have been deleted. <TextLink href={`/forms/${form}`}>Back to the fields</TextLink>
                </p>
            </>
        );
    }

    const types: FieldType[] = isNew ? TYPES.map((t) => t.id) : (field?.types ?? [draft.type]);
    const choice = CHOICE_TYPES.includes(draft.type);
    const ruleKeys = rulesFor(draft.type);

    const run = async <T extends { error?: unknown }>(change: () => Promise<T>) => {
        setBusy(true);
        setSaveError(null);
        setSaved(false);
        try {
            const result = await confirmed(change);
            if (result.error) setSaveError(result.error);
            return result;
        } catch (e) {
            setSaveError(e);
            return null;
        } finally {
            setBusy(false);
        }
    };

    const save = async (event: React.FormEvent) => {
        event.preventDefault();
        const rules = rulesToSend(draft);
        const common = {
            required: draft.required,
            displays: draft.displays,
            visible_to: draft.visibleTo,
            audience_default: draft.audienceDefault,
            audience_choosable: draft.audienceChoosable,
            searchable: draft.searchable,
        };
        if (isNew) {
            const clean = (words: Record<string, string>) =>
                Object.fromEntries(Object.entries(words).map(([l, t]) => [l, t.trim()]).filter(([, t]) => t !== ''));
            const result = await run(() =>
                api.POST('/api/v1/admin/fields', {
                    body: {
                        form,
                        name: draft.name.trim(),
                        type: draft.type,
                        list: choice ? draft.list || null : null,
                        unique: draft.unique,
                        rules,
                        labels: clean(draft.labels),
                        help: clean(draft.help),
                        ...common,
                    },
                }),
            );
            if (result?.data) router.replace(`/forms/${form}/${result.data.id}`);
            return;
        }
        if (!field) return;
        const result = await run(() =>
            api.PATCH('/api/v1/admin/fields/{id}', {
                params: { path: { id: field.id } },
                body: {
                    type: draft.type !== field.type ? draft.type : undefined,
                    // Only a change of rules is sent, so rules the server
                    // can't read stay as they are until someone sets new ones.
                    rules:
                        draft.type !== field.type || JSON.stringify(rules) !== JSON.stringify(rulesOf(field.type, field.rules))
                            ? rules
                            : undefined,
                    list: choice && draft.list !== (field.list ?? '') ? draft.list : undefined,
                    labels: labelChanges(field.labels, draft.labels, locales),
                    help: labelChanges(field.help, draft.help, locales),
                    ...common,
                },
            }),
        );
        if (result?.data) {
            const updated = result.data;
            fields.setData({ ...fields.data!, fields: fields.data!.fields.map((f) => (f.id === updated.id ? updated : f)) });
            setSaved(true);
        }
    };

    const remove = async () => {
        if (!field) return;
        if (!window.confirm(`Delete the field “${field.name}”? Every profile’s value for it is removed, and this can’t be undone.`)) return;
        const result = await run(() => api.DELETE('/api/v1/admin/fields/{id}', { params: { path: { id: field.id } } }));
        if (result && !result.error) router.push(`/forms/${form}`);
    };

    const hide = async () => {
        if (!field) return;
        const result = await run(() =>
            api.PATCH('/api/v1/admin/fields/{id}', { params: { path: { id: field.id } }, body: { displays: [] } }),
        );
        if (result?.data) {
            const updated = result.data;
            fields.setData({ ...fields.data!, fields: fields.data!.fields.map((f) => (f.id === updated.id ? updated : f)) });
            setDraft(draftOf(updated));
            setSaved(true);
        }
    };

    const toggle = <T,>(items: T[], item: T, on: boolean) => (on ? [...items, item] : items.filter((i) => i !== item));
    const hasFieldErrors = (problemOf(saveError)?.errors?.length ?? 0) > 0;

    return (
        <form onSubmit={(e) => void save(e)} className="space-y-4">
            <PageHeader
                title={isNew ? `New field for ${formTitle.toLowerCase()}` : (field?.labels[locales[0] ?? 'en'] ?? field?.name ?? 'Field')}
                description={
                    isNew
                        ? 'Its name is what apps send and can’t change once the field is made.'
                        : field?.standard
                          ? 'A standard field: change it, or hide it by showing it nowhere.'
                          : undefined
                }
                actions={<TextLink href={`/forms/${form}`}>All fields</TextLink>}
            />
            <div ref={notice} className="scroll-mt-24" />
            {saveError ? <Notice tone="error">{hasFieldErrors ? 'Some fields need changes; they’re marked in red.' : problemText(saveError)}</Notice> : null}
            {saved ? <Notice tone="ok">Saved. Forms and profiles show it now.</Notice> : null}
            {field?.rules_invalid ? (
                <Notice tone="error">The stored rules can’t be read, so forms and profiles leave this field out. Set its rules and save to bring it back.</Notice>
            ) : null}

            <Card className="space-y-4">
                <h2 className="text-sm font-semibold">Field</h2>
                <div className="grid gap-4 sm:grid-cols-2">
                    <Field label="Name" hint={isNew ? 'Lowercase letters, digits and underscores, starting with a letter; at most 32.' : 'Fixed once made.'} error={errors.name}>
                        <Input
                            value={draft.name}
                            readOnly={!isNew}
                            required
                            maxLength={32}
                            pattern="[a-z][a-z0-9_]*"
                            className="font-mono"
                            onChange={(e) => set({ name: e.target.value })}
                        />
                    </Field>
                    <Field
                        label="Type"
                        hint={isNew ? undefined : types.length > 1 ? 'Only types that ask for the same kind of value.' : 'This type can’t change.'}
                        error={errors.type}
                    >
                        <Select
                            value={draft.type}
                            disabled={types.length < 2}
                            onChange={(e) => {
                                const type = e.target.value as FieldType;
                                set({ type, unique: draft.unique && UNIQUE_TYPES.includes(type) });
                            }}
                        >
                            {types.map((t) => (
                                <option key={t} value={t}>
                                    {typeTitle(t)}
                                </option>
                            ))}
                        </Select>
                    </Field>
                    {choice && (
                        <Field label="List" hint="The values to choose from." error={errors.list}>
                            <Select value={draft.list} required onChange={(e) => set({ list: e.target.value })}>
                                <option value="">Choose a list…</option>
                                {(lists.data?.lists ?? []).map((l) => (
                                    <option key={l.key} value={l.key}>
                                        {l.labels[locales[0] ?? 'en'] ? `${l.labels[locales[0] ?? 'en']} (${l.key})` : l.key}
                                    </option>
                                ))}
                            </Select>
                        </Field>
                    )}
                </div>
                {ruleKeys.length > 0 && (
                    <fieldset className="space-y-2">
                        <legend className="text-sm text-gray-700 dark:text-gray-300">Rules</legend>
                        <div className="grid gap-4 sm:grid-cols-3">
                            {ruleKeys.map((key) => {
                                const rule = RULES[key];
                                if (!rule) return null;
                                const value = draft.rules[key];
                                if (rule.kind === 'switch') {
                                    return (
                                        <div key={key} className="flex items-center gap-3 pt-6">
                                            <Switch label={rule.label} checked={value === true} onChange={(on) => set({ rules: { ...draft.rules, [key]: on } })} />
                                            <span className="text-sm">{rule.label}</span>
                                        </div>
                                    );
                                }
                                return (
                                    <Field key={key} label={rule.label} hint={rule.hint}>
                                        <Input
                                            type={rule.kind === 'number' ? 'number' : 'text'}
                                            inputMode={rule.kind === 'number' ? 'decimal' : undefined}
                                            className={rule.kind === 'text' ? 'font-mono' : 'tabular-nums'}
                                            value={typeof value === 'string' ? value : ''}
                                            onChange={(e) => set({ rules: { ...draft.rules, [key]: e.target.value } })}
                                        />
                                    </Field>
                                );
                            })}
                        </div>
                        {errors.rules && <p className="text-xs italic text-danger">{errors.rules}</p>}
                    </fieldset>
                )}
                <div className="flex flex-wrap gap-x-8 gap-y-3">
                    <label className="flex items-center gap-3 text-sm">
                        <Switch label="Required" checked={draft.required} onChange={(required) => set({ required })} />
                        Required
                    </label>
                    {UNIQUE_TYPES.includes(draft.type) && (
                        <label className="flex items-center gap-3 text-sm">
                            <Switch label="Unique" checked={draft.unique} disabled={!isNew} onChange={(unique) => set({ unique })} />
                            No two profiles alike{isNew ? '' : ' (fixed once made)'}
                        </label>
                    )}
                    <label className="flex items-center gap-3 text-sm">
                        <Switch label="Searchable" checked={draft.searchable} onChange={(searchable) => set({ searchable })} />
                        Searchable
                    </label>
                </div>
                {errors.unique && <p className="text-xs italic text-danger">{errors.unique}</p>}
            </Card>

            <Card className="space-y-4">
                <h2 className="text-sm font-semibold">Where it shows and who sees it</h2>
                <fieldset>
                    <legend className="mb-2 text-sm text-gray-700 dark:text-gray-300">Shown in</legend>
                    <div className="flex flex-wrap gap-x-6 gap-y-2">
                        {DISPLAYS.map((d) => (
                            <label key={d.id} className="flex items-center gap-2 text-sm" title={d.hint}>
                                <input
                                    type="checkbox"
                                    className="size-4 accent-[var(--accent)]"
                                    checked={draft.displays.includes(d.id)}
                                    onChange={(e) => set({ displays: toggle(draft.displays, d.id, e.target.checked) })}
                                />
                                {d.title}
                                <span className="text-xs text-muted">{d.hint}</span>
                            </label>
                        ))}
                    </div>
                    <p className="mt-1 text-xs text-gray-600 dark:text-gray-400">None hides the field.</p>
                </fieldset>
                <fieldset>
                    <legend className="mb-2 text-sm text-gray-700 dark:text-gray-300">Roles that see it in profiles and cards</legend>
                    <div className="flex flex-wrap gap-x-6 gap-y-2">
                        {(roles.data ?? []).map((r) => (
                            <label key={r.key} className="flex items-center gap-2 text-sm">
                                <input
                                    type="checkbox"
                                    className="size-4 accent-[var(--accent)]"
                                    checked={draft.visibleTo.includes(r.key)}
                                    onChange={(e) => set({ visibleTo: toggle(draft.visibleTo, r.key, e.target.checked) })}
                                />
                                {r.title}
                            </label>
                        ))}
                    </div>
                    <p className="mt-1 text-xs text-gray-600 dark:text-gray-400">None: everyone the value’s audience reaches.</p>
                    {errors.visible_to && <p className="mt-1 text-xs italic text-danger">{errors.visible_to}</p>}
                </fieldset>
                <div className="grid gap-4 sm:grid-cols-2">
                    <Field label="Who sees a value" hint="Unless its owner chooses, where they may.">
                        <Select value={draft.audienceDefault} onChange={(e) => set({ audienceDefault: e.target.value as FieldAudience })}>
                            {AUDIENCES.map((a) => (
                                <option key={a.id} value={a.id}>
                                    {a.title}
                                </option>
                            ))}
                        </Select>
                    </Field>
                    <label className="flex items-center gap-3 pt-6 text-sm">
                        <Switch label="Owners choose who sees it" checked={draft.audienceChoosable} onChange={(audienceChoosable) => set({ audienceChoosable })} />
                        Owners choose who sees it
                    </label>
                </div>
            </Card>

            <Card className="space-y-4">
                <h2 className="text-sm font-semibold">Words</h2>
                {locales.map((locale) => (
                    <div key={locale} className="grid gap-4 sm:grid-cols-[4rem_1fr_2fr]">
                        <div className="pt-7 font-mono text-sm uppercase text-muted">{locale}</div>
                        <Field label="Label" error={errors[`labels.${locale}`]}>
                            <Input
                                lang={locale}
                                value={draft.labels[locale] ?? ''}
                                maxLength={200}
                                placeholder={draft.name || undefined}
                                onChange={(e) => set({ labels: { ...draft.labels, [locale]: e.target.value } })}
                            />
                        </Field>
                        <Field label="Help" error={errors[`help.${locale}`]}>
                            <Textarea
                                lang={locale}
                                rows={2}
                                className="font-sans"
                                value={draft.help[locale] ?? ''}
                                maxLength={1000}
                                onChange={(e) => set({ help: { ...draft.help, [locale]: e.target.value } })}
                            />
                        </Field>
                    </div>
                ))}
            </Card>

            <div className="flex flex-wrap items-center justify-between gap-3">
                <Button tone="primary" type="submit" disabled={busy}>
                    {isNew ? 'Add field' : 'Save'}
                </Button>
                {!isNew && field ? (
                    field.standard ? (
                        <Button type="button" disabled={busy || field.displays.length === 0} onClick={() => void hide()}>
                            {field.displays.length === 0 ? 'Hidden' : 'Hide'}
                        </Button>
                    ) : (
                        <Button type="button" tone="danger" disabled={busy} onClick={() => void remove()}>
                            Delete field
                        </Button>
                    )
                ) : null}
            </div>
        </form>
    );
}
