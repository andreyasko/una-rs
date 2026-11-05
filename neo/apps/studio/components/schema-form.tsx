'use client';

import { useState } from 'react';
import { Field, Input, Select, Switch, Textarea } from './ui';

/** The parts of JSON Schema that una-rs's settings and block parameters use. */
export type JsonSchema = {
    type?: string | string[];
    enum?: unknown[];
    properties?: Record<string, JsonSchema>;
    required?: string[];
    items?: JsonSchema;
    oneOf?: JsonSchema[];
    anyOf?: JsonSchema[];
    allOf?: JsonSchema[];
    $ref?: string;
    $defs?: Record<string, JsonSchema>;
    definitions?: Record<string, JsonSchema>;
    description?: string;
    title?: string;
    minimum?: number;
    maximum?: number;
    format?: string;
    default?: unknown;
};

type Defs = Record<string, JsonSchema>;

/** Follows `$ref`, merges `allOf` and drops a `null` alternative; reports whether null is allowed. */
function resolve(schema: JsonSchema, defs: Defs): { schema: JsonSchema; nullable: boolean } {
    let current = schema;
    let nullable = false;
    for (let depth = 0; depth < 8; depth++) {
        if (current.$ref) {
            const name = current.$ref.split('/').pop() ?? '';
            const target = defs[name];
            if (!target) break;
            current = { ...target, description: current.description ?? target.description };
            continue;
        }
        const alternatives = current.oneOf ?? current.anyOf;
        if (alternatives) {
            const rest = alternatives.filter((s) => s.type !== 'null');
            if (rest.length < alternatives.length) nullable = true;
            if (rest.length === 1 && rest[0]) {
                current = { ...rest[0], description: current.description ?? rest[0].description };
                continue;
            }
            // String-only alternatives with one value each, as utoipa writes documented enums.
            const values = rest.flatMap((s) => s.enum ?? []);
            if (values.length === rest.length && rest.every((s) => s.enum?.length === 1)) {
                current = { type: 'string', enum: values, description: current.description };
            }
            break;
        }
        if (current.allOf) {
            const merged: JsonSchema = { type: 'object', properties: {}, required: [], description: current.description };
            for (const part of current.allOf) {
                const { schema: p } = resolve(part, defs);
                Object.assign(merged.properties!, p.properties);
                merged.required!.push(...(p.required ?? []));
            }
            current = merged;
            continue;
        }
        break;
    }
    if (Array.isArray(current.type)) {
        const types = current.type.filter((t) => t !== 'null');
        if (types.length < current.type.length) nullable = true;
        current = { ...current, type: types.length === 1 ? types[0] : types };
    }
    return { schema: current, nullable };
}

function label(key: string): string {
    const text = key.replace(/_/g, ' ');
    return text.charAt(0).toUpperCase() + text.slice(1);
}

type FieldProps = {
    name: string;
    schema: JsonSchema;
    defs: Defs;
    value: unknown;
    onChange: (value: unknown) => void;
    errors: Record<string, string>;
    path: string;
};

function SchemaField({ name, schema: raw, defs, value, onChange, errors, path }: FieldProps) {
    const { schema, nullable } = resolve(raw, defs);
    const hint = schema.description?.split('\n').join(' ');
    const error = errors[path];
    const title = schema.title ?? label(name);

    if (schema.enum) {
        return (
            <Field label={title} hint={hint} error={error}>
                <Select value={value == null ? '' : String(value)} onChange={(e) => onChange(e.target.value === '' ? null : e.target.value)}>
                    {(nullable || value == null) && <option value="">—</option>}
                    {schema.enum.map((option) => (
                        <option key={String(option)} value={String(option)}>
                            {String(option)}
                        </option>
                    ))}
                </Select>
            </Field>
        );
    }

    switch (schema.type) {
        case 'boolean':
            return (
                <div className="flex items-start justify-between gap-4">
                    <div>
                        <div className="text-sm font-medium">{title}</div>
                        {hint && <div className="text-xs text-muted">{hint}</div>}
                        {error && <div className="text-xs text-danger">{error}</div>}
                    </div>
                    <Switch label={title} checked={value === true} onChange={onChange} />
                </div>
            );
        case 'integer':
        case 'number': {
            const range = [schema.minimum != null && `at least ${schema.minimum}`, schema.maximum != null && `at most ${schema.maximum}`]
                .filter(Boolean)
                .join(', ');
            return (
                <Field label={title} hint={[hint, range && `(${range})`].filter(Boolean).join(' ')} error={error}>
                    <Input
                        type="number"
                        inputMode={schema.type === 'integer' ? 'numeric' : 'decimal'}
                        step={schema.type === 'integer' ? 1 : 'any'}
                        min={schema.minimum}
                        max={schema.maximum}
                        value={value == null ? '' : String(value)}
                        onChange={(e) => {
                            const text = e.target.value;
                            onChange(text === '' ? (nullable ? null : undefined) : Number(text));
                        }}
                    />
                </Field>
            );
        }
        case 'string':
            // Rich text (`*_html`) gets room to write in.
            if (name.endsWith('_html') || name === 'body_html')
                return (
                    <Field label={title} hint={hint ?? 'HTML: paragraphs, headings, lists, links. Anything else is removed when saved.'} error={error}>
                        <textarea
                            rows={10}
                            value={value == null ? '' : String(value)}
                            onChange={(e) => onChange(e.target.value === '' && nullable ? null : e.target.value)}
                            className="field w-full rounded-lg px-3 py-2 font-mono text-xs leading-5"
                        />
                    </Field>
                );
            return (
                <Field label={title} hint={hint} error={error}>
                    <Input
                        type={schema.format === 'uri' ? 'url' : 'text'}
                        value={value == null ? '' : String(value)}
                        onChange={(e) => onChange(e.target.value === '' && nullable ? null : e.target.value)}
                    />
                </Field>
            );
        case 'array': {
            const items = schema.items ? resolve(schema.items, defs).schema : undefined;
            if (items?.type === 'string' && !items.enum) {
                return <StringList title={title} hint={hint} error={error} value={value} nullable={nullable} onChange={onChange} />;
            }
            break;
        }
        case 'object':
            if (schema.properties) {
                const object = (value && typeof value === 'object' ? value : {}) as Record<string, unknown>;
                return (
                    <fieldset className="space-y-4 rounded-md border border-line p-3">
                        <legend className="px-1 text-sm font-medium">{title}</legend>
                        {hint && <p className="text-xs text-muted">{hint}</p>}
                        <SchemaFields schema={schema} defs={defs} value={object} onChange={onChange} errors={errors} path={path} />
                    </fieldset>
                );
            }
            break;
    }
    return <JsonField title={title} hint={hint} error={error} value={value} onChange={onChange} />;
}

/** One item per line; empty means `null` where allowed. */
function StringList({ title, hint, error, value, nullable, onChange }: {
    title: string;
    hint?: string;
    error?: string;
    value: unknown;
    nullable: boolean;
    onChange: (value: unknown) => void;
}) {
    const lines = Array.isArray(value) ? value.join('\n') : '';
    return (
        <Field label={title} hint={[hint, 'One per line.'].filter(Boolean).join(' ')} error={error}>
            <Textarea
                rows={Math.min(8, Math.max(2, (Array.isArray(value) ? value.length : 0) + 1))}
                defaultValue={lines}
                onChange={(e) => {
                    const items = e.target.value.split('\n').map((s) => s.trim()).filter(Boolean);
                    onChange(items.length || !nullable ? items : null);
                }}
            />
        </Field>
    );
}

/** Raw JSON, for shapes the form doesn't know. */
function JsonField({ title, hint, error, value, onChange }: {
    title: string;
    hint?: string;
    error?: string;
    value: unknown;
    onChange: (value: unknown) => void;
}) {
    const [text, setText] = useState(() => JSON.stringify(value ?? null, null, 2));
    const [invalid, setInvalid] = useState(false);
    return (
        <Field label={title} hint={hint ?? 'JSON'} error={error ?? (invalid ? 'This isn’t valid JSON.' : undefined)}>
            <Textarea
                rows={Math.min(12, text.split('\n').length + 1)}
                value={text}
                onChange={(e) => {
                    setText(e.target.value);
                    try {
                        onChange(JSON.parse(e.target.value));
                        setInvalid(false);
                    } catch {
                        setInvalid(true);
                    }
                }}
            />
        </Field>
    );
}

function SchemaFields({ schema, defs, value, onChange, errors, path }: {
    schema: JsonSchema;
    defs: Defs;
    value: Record<string, unknown>;
    onChange: (value: Record<string, unknown>) => void;
    errors: Record<string, string>;
    path: string;
}) {
    return (
        <>
            {Object.entries(schema.properties ?? {}).map(([key, property]) => (
                <SchemaField
                    key={key}
                    name={key}
                    schema={property}
                    defs={defs}
                    value={value[key]}
                    errors={errors}
                    path={path ? `${path}.${key}` : key}
                    onChange={(next) => {
                        const copy = { ...value };
                        if (next === undefined) delete copy[key];
                        else copy[key] = next;
                        onChange(copy);
                    }}
                />
            ))}
        </>
    );
}

/**
 * A form for an object described by `schema`. Unknown shapes fall back to a
 * JSON editor, so every value stays editable. `errors` are keyed by field path.
 */
export function SchemaForm({ schema, value, onChange, errors = {}, path = '' }: {
    schema: JsonSchema;
    value: Record<string, unknown>;
    onChange: (value: Record<string, unknown>) => void;
    errors?: Record<string, string>;
    path?: string;
}) {
    const defs = { ...schema.definitions, ...schema.$defs };
    const { schema: root } = resolve(schema, defs);
    if (!root.properties || Object.keys(root.properties).length === 0) {
        return Object.keys(value).length ? (
            <JsonField title="Value" value={value} onChange={(v) => onChange((v ?? {}) as Record<string, unknown>)} />
        ) : (
            <p className="text-sm text-muted">Nothing to set.</p>
        );
    }
    return (
        <div className="space-y-4">
            <SchemaFields schema={root} defs={defs} value={value} onChange={onChange} errors={errors} path={path} />
        </div>
    );
}
