/**
 * A settings group's form, made from its JSON Schema (`SettingsGroupInfo`,
 * self-contained: what it refers to is in its `$defs`). Every word is the
 * catalog's (docs/web-studio.md, "Configuration"): a field is
 * `form.<group>.<path>`, its help `….help`, a choice `….<value>`; a nested
 * field's path drops list indexes and map keys (`form.oauth.clients.id`).
 * A key the catalog lacks reads as the field's name. Errors come from the
 * problem's `errors`, by the path una-rs names (`clients[0].id`); a field
 * that holds a list or a map also shows those under it
 * (`clients[0].redirect_uris[1]` at the list of addresses).
 *
 * Rows of a list or a map keep their controls while they are typed into:
 * a list's rows are keyed by an id of their own, a map's by its keys, so an
 * edit never draws a row again (which would lose the focus).
 *
 * What it draws: booleans as switches, numbers with their bounds, choices
 * as a select, text, lists of text one per line, lists of objects and maps
 * as rows to add and remove, objects as fieldsets. A shape it doesn't know
 * is edited as JSON, so every value stays editable.
 */
import { createSignal, For, Show, untrack } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { FieldError } from '../app/api';
import { has, t } from '../app/i18n';
import { ChoiceSelect } from '../ui/form-controls';
import { humanize } from './load';
import { parseNumber } from './numbers';

export type JsonSchema = {
    type?: string | string[];
    enum?: unknown[];
    properties?: Record<string, JsonSchema>;
    additionalProperties?: JsonSchema | boolean;
    required?: string[];
    items?: JsonSchema;
    oneOf?: JsonSchema[];
    anyOf?: JsonSchema[];
    allOf?: JsonSchema[];
    $ref?: string;
    $defs?: Record<string, JsonSchema>;
    minimum?: number;
    maximum?: number;
    format?: string;
    default?: unknown;
};

type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
type Defs = Record<string, JsonSchema>;

/** Follows `$ref`, merges `allOf`, folds single-value alternatives into an enum; says whether null is allowed. */
export function resolve(schema: JsonSchema, defs: Defs): { schema: JsonSchema; nullable: boolean } {
    let current = schema;
    let nullable = false;
    for (let depth = 0; depth < 8; depth++) {
        if (current.$ref) {
            const target = defs[current.$ref.split('/').pop() ?? ''];
            if (!target) break;
            current = target;
            continue;
        }
        const alternatives = current.oneOf ?? current.anyOf;
        if (alternatives) {
            const rest = alternatives.filter((s) => s.type !== 'null');
            if (rest.length < alternatives.length) nullable = true;
            if (rest.length === 1) {
                current = rest[0];
                continue;
            }
            if (rest.every((s) => s.enum?.length === 1)) current = { type: 'string', enum: rest.flatMap((s) => s.enum ?? []) };
            break;
        }
        if (current.allOf) {
            const merged: JsonSchema = { type: 'object', properties: {} };
            for (const part of current.allOf) Object.assign(merged.properties!, resolve(part, defs).schema.properties);
            current = merged;
            continue;
        }
        break;
    }
    if (Array.isArray(current.type)) {
        const types = current.type.filter((x) => x !== 'null');
        if (types.length < current.type.length) nullable = true;
        current = { ...current, type: types.length === 1 ? types[0] : types };
    }
    return { schema: current, nullable };
}

type Ctx = {
    group: string;
    defs: Defs;
    errors: () => FieldError[];
    /** A field's own complaint, made here (a number that isn't one, JSON that doesn't parse). */
    local: (path: string, problem: string | null) => void;
    localOf: (path: string) => string | null;
    /** Whether a top-level field is shown but not the viewer's to change. */
    locked: (name: string) => boolean;
};

const words = (ctx: Ctx, key: string) => `form.${ctx.group}${key ? `.${key}` : ''}`;
const labelOf = (ctx: Ctx, key: string, name: string) => (has(words(ctx, key)) ? t(words(ctx, key)) : humanize(name));
const helpOf = (ctx: Ctx, key: string) => (has(`${words(ctx, key)}.help`) ? t(`${words(ctx, key)}.help`) : null);
const choiceOf = (ctx: Ctx, key: string, value: unknown) => {
    const k = `${words(ctx, key)}.${String(value)}`;
    return has(k) ? t(k) : String(value);
};
const idOf = (ctx: Ctx, path: string) => `f-${ctx.group}-${path.replace(/[^a-z0-9_]+/gi, '-')}`;

/** The words for a field's error: its own, else (`within`, for a list, a map or JSON) the first of what it holds. */
function errorOf(ctx: Ctx, path: string, within = false): string | null {
    const local = ctx.localOf(path);
    if (local) return local;
    const e = ctx.errors().find((x) => x.field === path) ?? (within ? ctx.errors().find((x) => x.field.startsWith(`${path}[`) || x.field.startsWith(`${path}.`)) : undefined);
    if (!e) return null;
    return has(`problem.${e.code}`) ? t(`problem.${e.code}`) : t('web.problem.field', { code: e.code });
}

/** An error at a fieldset's own path (a list's or a map's), under its legend. */
function GroupError(props: { ctx: Ctx; path: string }): JSX.Element {
    return (
        <Show when={errorOf(props.ctx, props.path)}>
            {(text) => (
                <span class="field-error" data-ui="field-error">
                    {text()}
                </span>
            )}
        </Show>
    );
}

/** The label, help and error around one control, tied to it by id. */
function Field(props: { ctx: Ctx; path: string; label: string; help: string | null; children: (aria: Record<string, string | undefined>) => JSX.Element; inline?: boolean; within?: boolean }) {
    const id = () => idOf(props.ctx, props.path);
    const error = () => errorOf(props.ctx, props.path, props.within);
    const describedBy = () => [props.help ? `${id()}-help` : '', error() ? `${id()}-error` : ''].filter(Boolean).join(' ') || undefined;
    // Read as the control's attributes change, so an error coming or going never makes the control again (and loses the focus).
    const aria = {
        get id() {
            return id();
        },
        get 'aria-describedby'() {
            return describedBy();
        },
        get 'aria-invalid'() {
            return error() ? 'true' : undefined;
        },
    };
    const control = untrack(() => props.children(aria));
    return (
        <div class={props.inline ? 'ui-field inline' : 'ui-field'} data-ui="setting" data-path={props.path}>
            <label class="ui-label" for={id()}>
                {props.label}
            </label>
            {control}
            <Show when={props.help}>
                <span class="ui-help" id={`${id()}-help`}>
                    {props.help}
                </span>
            </Show>
            <Show when={error()}>
                <span class="field-error" id={`${id()}-error`} data-ui="field-error">
                    {error()}
                </span>
            </Show>
        </div>
    );
}

/** One value of the form: its control, by its schema. */
function Value(props: { ctx: Ctx; name: string; key: string; path: string; schema: JsonSchema; value: Json | undefined; onChange: (v: Json | undefined) => void }): JSX.Element {
    const resolved = () => resolve(props.schema, props.ctx.defs);
    const s = () => resolved().schema;
    const label = () => labelOf(props.ctx, props.key, props.name);
    const help = () => helpOf(props.ctx, props.key);
    const kind = (): string => {
        const x = s();
        if (x.enum) return 'enum';
        if (x.type === 'boolean') return resolved().nullable ? 'tristate' : 'boolean';
        if (x.type === 'integer' || x.type === 'number') return 'number';
        if (x.type === 'string') return 'string';
        if (x.type === 'array') {
            const items = x.items ? resolve(x.items, props.ctx.defs).schema : null;
            if (items?.type === 'string' && !items.enum) return 'lines';
            if (items?.type === 'object' && items.properties) return 'objects';
            return 'json';
        }
        if (x.type === 'object' && x.properties) return 'object';
        if (x.type === 'object' && x.additionalProperties && typeof x.additionalProperties === 'object') return 'map';
        return 'json';
    };
    return (
        <Switch2 kind={kind()}>
            {{
                boolean: () => (
                    <Field ctx={props.ctx} path={props.path} label={label()} help={help()} inline>
                        {(aria) => <input {...aria} type="checkbox" role="switch" class="ui-switch" checked={props.value === true} onChange={(e) => props.onChange(e.currentTarget.checked)} />}
                    </Field>
                ),
                tristate: () => (
                    <Field ctx={props.ctx} path={props.path} label={label()} help={help()}>
                        {(aria) => (
                            <ChoiceSelect
                                aria={aria}
                                none={t('web.studio.settings.default')}
                                choices={[
                                    { value: 'on', label: t('web.studio.settings.on') },
                                    { value: 'off', label: t('web.studio.settings.off') },
                                ]}
                                value={props.value === true ? 'on' : props.value === false ? 'off' : ''}
                                onChange={(v) => props.onChange(v === '' ? null : v === 'on')}
                            />
                        )}
                    </Field>
                ),
                enum: () => (
                    <Field ctx={props.ctx} path={props.path} label={label()} help={help()}>
                        {(aria) => (
                            <ChoiceSelect
                                aria={aria}
                                none={resolved().nullable || props.value == null ? t('web.studio.settings.default') : undefined}
                                choices={(s().enum ?? []).map((o) => ({ value: String(o), label: choiceOf(props.ctx, props.key, o) }))}
                                value={props.value == null ? '' : String(props.value)}
                                onChange={(v) => props.onChange(v === '' ? null : v)}
                            />
                        )}
                    </Field>
                ),
                number: () => <NumberValue {...props} label={label()} help={help()} schema={s()} nullable={resolved().nullable} />,
                string: () => (
                    <Field ctx={props.ctx} path={props.path} label={label()} help={help()}>
                        {(aria) =>
                            props.name.endsWith('_html') || props.name === 'slogan' ? (
                                <textarea {...aria} class="ui-input" rows={3} value={String(props.value ?? '')} onInput={(e) => props.onChange(e.currentTarget.value === '' && resolved().nullable ? null : e.currentTarget.value)} />
                            ) : (
                                <input
                                    {...aria}
                                    class="ui-input"
                                    type={s().format === 'uri' ? 'url' : props.name.endsWith('email') ? 'email' : 'text'}
                                    value={String(props.value ?? '')}
                                    onInput={(e) => props.onChange(e.currentTarget.value === '' && resolved().nullable ? null : e.currentTarget.value)}
                                />
                            )
                        }
                    </Field>
                ),
                lines: () => <LinesValue {...props} label={label()} help={help()} nullable={resolved().nullable} />,
                object: () => (
                    <fieldset class="setting-group" data-ui="setting" data-path={props.path}>
                        <legend>{label()}</legend>
                        <Show when={help()}>
                            <p class="ui-help">{help()}</p>
                        </Show>
                        <Fields ctx={props.ctx} schema={s()} prefix={props.key} path={props.path} value={(props.value ?? {}) as Record<string, Json>} onChange={props.onChange} />
                    </fieldset>
                ),
                objects: () => <ObjectsValue {...props} label={label()} help={help()} schema={s()} />,
                map: () => <MapValue {...props} label={label()} help={help()} schema={s()} />,
                json: () => <JsonValue {...props} label={label()} help={help()} />,
            }}
        </Switch2>
    );
}

/** Renders the entry of `children` named by `kind`. */
function Switch2(props: { kind: string; children: Record<string, () => JSX.Element> }): JSX.Element {
    return <>{props.children[props.kind]?.() ?? props.children.json()}</>;
}

type ValueProps = Parameters<typeof Value>[0] & { label: string; help: string | null };

/** A number kept as typed, so it can be empty or half-written while typing; the value changes when it is one. */
function NumberValue(props: ValueProps & { nullable: boolean }): JSX.Element {
    const [text, setText] = createSignal(props.value == null ? '' : String(props.value));
    const integer = () => props.schema.type === 'integer';
    const bounds = () => [props.schema.minimum != null && (props.schema.minimum !== 0 || props.schema.maximum != null) ? `≥ ${props.schema.minimum}` : '', props.schema.maximum != null ? `≤ ${props.schema.maximum}` : ''].filter(Boolean).join(', ');
    const onInput = (raw: string) => {
        setText(raw);
        const trimmed = raw.trim();
        if (trimmed === '' && props.nullable) {
            props.ctx.local(props.path, null);
            return props.onChange(null);
        }
        const parsed = parseNumber(trimmed, { integer: integer() });
        props.ctx.local(props.path, parsed.error ? t(parsed.error) : null);
        if (parsed.value !== undefined) props.onChange(parsed.value);
    };
    return (
        <Field ctx={props.ctx} path={props.path} label={props.label} help={[props.help, bounds()].filter(Boolean).join(' ') || null}>
            {(aria) => (
                <input
                    {...aria}
                    class="ui-input narrow"
                    type="text"
                    inputmode={integer() ? 'numeric' : 'decimal'}
                    value={text()}
                    onInput={(e) => onInput(e.currentTarget.value)}
                />
            )}
        </Field>
    );
}

/** A list of text, one per line; the text is kept as typed so empty lines can be written. */
function LinesValue(props: ValueProps & { nullable: boolean }): JSX.Element {
    const [text, setText] = createSignal(Array.isArray(props.value) ? (props.value as string[]).join('\n') : '');
    return (
        <Field ctx={props.ctx} path={props.path} label={props.label} help={[props.help, t('web.studio.settings.one_per_line')].filter(Boolean).join(' ')} within>
            {(aria) => (
                <textarea
                    {...aria}
                    class="ui-input"
                    rows={Math.min(8, Math.max(2, text().split('\n').length + 1))}
                    value={text()}
                    onInput={(e) => {
                        setText(e.currentTarget.value);
                        const items = e.currentTarget.value.split('\n').map((x) => x.trim()).filter(Boolean);
                        props.onChange(items.length || !props.nullable ? items : null);
                    }}
                />
            )}
        </Field>
    );
}

/** A list of objects: one fieldset each, added and removed. */
function ObjectsValue(props: ValueProps): JSX.Element {
    const items = () => (Array.isArray(props.value) ? (props.value as Record<string, Json>[]) : []);
    const item = () => resolve(props.schema.items ?? {}, props.ctx.defs).schema;
    const blank = (): Record<string, Json> => Object.fromEntries(Object.entries(item().properties ?? {}).map(([k, v]) => [k, defaultOf(resolve(v, props.ctx.defs).schema)]));
    // Each row's id, kept beside the list: an edit replaces the row's object but not its id, so its controls stay.
    let next = 0;
    const fresh = () => `r${next++}`;
    let ids: string[] = items().map(fresh);
    const rows = () => {
        const n = items().length;
        if (ids.length !== n) ids = n > ids.length ? [...ids, ...Array.from({ length: n - ids.length }, fresh)] : ids.slice(0, n);
        return ids;
    };
    const at = (id: string) => rows().indexOf(id);
    const change = (id: string, v: Record<string, Json>) => props.onChange(items().map((x, j) => (j === at(id) ? v : x)));
    const remove = (id: string) => {
        const i = at(id);
        ids = ids.filter((x) => x !== id);
        props.onChange(items().filter((_, j) => j !== i));
    };
    const add = () => {
        ids = [...rows(), fresh()];
        props.onChange([...items(), blank()]);
    };
    return (
        <fieldset class="setting-group" data-ui="setting" data-path={props.path}>
            <legend>{props.label}</legend>
            <Show when={props.help}>
                <p class="ui-help">{props.help}</p>
            </Show>
            <GroupError ctx={props.ctx} path={props.path} />
            <Show when={items().length === 0}>
                <p class="muted">{t('web.studio.settings.none_yet')}</p>
            </Show>
            <For each={rows()}>
                {(id) => (
                    <div class="setting-row" data-ui="setting-item">
                        <Fields
                            ctx={props.ctx}
                            schema={item()}
                            prefix={props.key}
                            path={`${props.path}[${at(id)}]`}
                            value={items()[at(id)] ?? {}}
                            onChange={(v) => change(id, v as Record<string, Json>)}
                        />
                        <button type="button" class="button small" onClick={() => remove(id)}>
                            {t('web.studio.settings.remove')}
                        </button>
                    </div>
                )}
            </For>
            <div>
                <button type="button" class="button small" data-ui="setting-add" onClick={add}>
                    {t('web.studio.settings.add')}
                </button>
            </div>
        </fieldset>
    );
}

/** A map: a row per key, its value by the map's schema. */
function MapValue(props: ValueProps): JSX.Element {
    const map = () => (props.value ?? {}) as Record<string, Json>;
    const entries = () => Object.entries(map());
    const keys = () => Object.keys(map());
    const inner = () => resolve(props.schema.additionalProperties as JsonSchema, props.ctx.defs).schema;
    const rename = (from: string, to: string) => {
        const out: Record<string, Json> = {};
        for (const [k, v] of entries()) out[k === from ? to : k] = v;
        props.onChange(out);
    };
    const setValue = (key: string, v: Json | undefined) => props.onChange({ ...Object.fromEntries(entries()), [key]: v ?? null });
    const remove = (key: string) => props.onChange(Object.fromEntries(entries().filter(([k]) => k !== key)));
    const add = () => {
        let key = 'new';
        for (let i = 2; entries().some(([k]) => k === key); i++) key = `new${i}`;
        props.onChange({ ...Object.fromEntries(entries()), [key]: defaultOf(inner()) });
    };
    return (
        <fieldset class="setting-group" data-ui="setting" data-path={props.path}>
            <legend>{props.label}</legend>
            <Show when={props.help}>
                <p class="ui-help">{props.help}</p>
            </Show>
            <GroupError ctx={props.ctx} path={props.path} />
            <Show when={entries().length === 0}>
                <p class="muted">{t('web.studio.settings.none_yet')}</p>
            </Show>
            {/* Keyed by the map's keys, which an edit of a value keeps: the row and its focus stay. */}
            <For each={keys()}>
                {(key) => (
                    <div class="setting-row">
                        <label class="ui-field">
                            <span class="ui-label">{t('web.studio.settings.key')}</span>
                            <input class="ui-input narrow" value={key} onChange={(e) => e.currentTarget.value.trim() && rename(key, e.currentTarget.value.trim())} />
                        </label>
                        <Show
                            when={inner().properties}
                            fallback={<Value ctx={props.ctx} name={props.name} key={props.key} path={`${props.path}.${key}`} schema={inner()} value={map()[key]} onChange={(v) => setValue(key, v)} />}
                        >
                            <Fields ctx={props.ctx} schema={inner()} prefix={props.key} path={`${props.path}.${key}`} value={(map()[key] ?? {}) as Record<string, Json>} onChange={(v) => setValue(key, v)} />
                        </Show>
                        <button type="button" class="button small" onClick={() => remove(key)}>
                            {t('web.studio.settings.remove')}
                        </button>
                    </div>
                )}
            </For>
            <div>
                <button type="button" class="button small" onClick={add}>
                    {t('web.studio.settings.add')}
                </button>
            </div>
        </fieldset>
    );
}

/** Raw JSON, for a shape the form doesn't know. */
function JsonValue(props: ValueProps): JSX.Element {
    const [text, setText] = createSignal(JSON.stringify(props.value ?? null, null, 2));
    return (
        <Field ctx={props.ctx} path={props.path} label={props.label} help={props.help ?? t('web.studio.settings.json')} within>
            {(aria) => (
                <textarea
                    {...aria}
                    class="ui-input code"
                    rows={Math.min(12, text().split('\n').length + 1)}
                    value={text()}
                    onInput={(e) => {
                        setText(e.currentTarget.value);
                        try {
                            props.onChange(JSON.parse(e.currentTarget.value) as Json);
                            props.ctx.local(props.path, null);
                        } catch {
                            props.ctx.local(props.path, t('web.studio.settings.not_json'));
                        }
                    }}
                />
            )}
        </Field>
    );
}

function defaultOf(schema: JsonSchema): Json {
    if (schema.default !== undefined) return schema.default as Json;
    if (schema.type === 'boolean') return false;
    if (schema.type === 'integer' || schema.type === 'number') return schema.minimum ?? 0;
    if (schema.type === 'array') return [];
    if (schema.type === 'object') return {};
    return '';
}

function Fields(props: { ctx: Ctx; schema: JsonSchema; prefix: string; path: string; value: Record<string, Json>; onChange: (v: Json) => void }): JSX.Element {
    return (
        <For each={Object.entries(props.schema.properties ?? {})}>
            {([name, schema]) => (
                <Locked locked={!props.path && props.ctx.locked(name)}>
                    <Value
                        ctx={props.ctx}
                        name={name}
                        key={props.prefix ? `${props.prefix}.${name}` : name}
                        path={props.path ? `${props.path}.${name}` : name}
                        schema={schema}
                        value={props.value[name]}
                        onChange={(v) => {
                            const next = { ...props.value };
                            if (v === undefined) delete next[name];
                            else next[name] = v;
                            props.onChange(next);
                        }}
                    />
                </Locked>
            )}
        </For>
    );
}

/** A field shown but not the viewer's to change: its controls disabled. */
function Locked(props: { locked: boolean; children: JSX.Element }): JSX.Element {
    return (
        <Show when={props.locked} fallback={props.children}>
            <fieldset class="setting-locked" disabled data-ui="setting-locked">
                {props.children}
            </fieldset>
        </Show>
    );
}

/** The form for one group's value. `local` collects the form's own complaints, which keep it from being sent. */
export function SchemaForm(props: {
    group: string;
    schema: JsonSchema;
    value: Record<string, Json>;
    onChange: (v: Record<string, Json>) => void;
    errors: FieldError[];
    onLocal: (problems: Record<string, string>) => void;
    /** Top-level fields to show but not to change; none when left out. */
    locked?: (name: string) => boolean;
}): JSX.Element {
    const [local, setLocal] = createSignal<Record<string, string>>({});
    const ctx: Ctx = {
        group: props.group,
        defs: props.schema.$defs ?? {},
        errors: () => props.errors,
        local: (path, problem) => {
            const next = { ...local() };
            if (problem) next[path] = problem;
            else delete next[path];
            setLocal(next);
            props.onLocal(next);
        },
        localOf: (path) => local()[path] ?? null,
        locked: (name) => props.locked?.(name) ?? false,
    };
    const root = () => resolve(props.schema, ctx.defs).schema;
    return (
        <Show when={Object.keys(root().properties ?? {}).length > 0} fallback={<p class="muted">{t('web.studio.settings.nothing')}</p>}>
            <div class="stack" data-ui="schema-form">
                <Fields ctx={ctx} schema={root()} prefix="" path="" value={props.value} onChange={(v) => props.onChange(v as Record<string, Json>)} />
            </div>
        </Show>
    );
}

export type { Json };
