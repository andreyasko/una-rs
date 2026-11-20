/**
 * Studio: settings groups, as forms generated from the JSON Schema una-rs
 * answers for each (`GET /admin/settings`). Loaded only when a Studio route
 * is opened, so members never download it.
 */
import { createMemo, createSignal, For, Loading, Errored, Show, Switch, Match } from 'solid-js';
import { createStore } from 'solid-js';
import { Link, useParams } from '@tanstack/solid-router';
import { why } from './pages';
import { get, send, type SettingsGroupInfo } from './api';

type JsonSchema = {
    type?: string | string[]; enum?: unknown[]; properties?: Record<string, JsonSchema>; items?: JsonSchema;
    oneOf?: JsonSchema[]; anyOf?: JsonSchema[]; allOf?: JsonSchema[]; $ref?: string;
    $defs?: Record<string, JsonSchema>; definitions?: Record<string, JsonSchema>;
    description?: string; minimum?: number; maximum?: number; default?: unknown;
};

/** Follows `$ref`, merges `allOf`, drops a `null` alternative (as Studio's schema-form.tsx does). */
function resolve(s: JsonSchema, defs: Record<string, JsonSchema>): JsonSchema {
    for (let i = 0; i < 8; i++) {
        if (s.$ref) { s = { ...defs[s.$ref.split('/').pop()!], description: s.description ?? defs[s.$ref.split('/').pop()!]?.description }; continue; }
        if (s.allOf?.length === 1) { s = { ...s.allOf[0], description: s.description }; continue; }
        const alts = s.anyOf ?? s.oneOf;
        if (alts) { const rest = alts.filter((a) => a.type !== 'null'); if (rest.length === 1) { s = { ...rest[0], description: s.description }; continue; } }
        if (Array.isArray(s.type)) { const t = s.type.filter((x) => x !== 'null'); if (t.length === 1) { s = { ...s, type: t[0] }; continue; } }
        break;
    }
    return s;
}

const groups = () => get<SettingsGroupInfo[]>('/admin/settings');

export function StudioIndex() {
    const list = createMemo(groups);
    return (
        <main>
            <h1>Studio · Settings</h1>
            <Errored fallback={(e: any) => <p class="error">{why(e)} (sign in as an administrator)</p>}>
                <Loading fallback={<p>Loading…</p>}>
                    <ul>
                        <For each={list()}>{(g) => <li><Link to="/studio/settings/$key" params={{ key: g.key }}>{g.key}</Link> <small>{g.module}</small></li>}</For>
                    </ul>
                </Loading>
            </Errored>
        </main>
    );
}

export function StudioSettings() {
    const params = useParams({ from: '/studio/settings/$key' });
    const group = createMemo(async () => (await groups()).find((g) => g.key === params().key)!);
    return (
        <main>
            <p><Link to="/studio">← Settings</Link></p>
            <Errored fallback={(e: any) => <p class="error">{why(e)}</p>}>
                <Loading fallback={<p>Loading…</p>}>
                    <SchemaForm group={group()} />
                </Loading>
            </Errored>
        </main>
    );
}

function SchemaForm(props: { group: SettingsGroupInfo }) {
    const root = props.group.schema as JsonSchema;
    const defs = { ...root.definitions, ...root.$defs };
    const [value, setValue] = createStore<Record<string, any>>(structuredClone(props.group.value as any));
    const [status, setStatus] = createSignal('');
    const save = async (e: SubmitEvent) => {
        e.preventDefault();
        setStatus('Saving…');
        const res = await send('PUT', `/admin/settings/${props.group.key}`, value, crypto.randomUUID());
        const body = await res.json().catch(() => ({}));
        setStatus(res.ok ? 'Saved' : `${res.status} ${body.code ?? ''}`);
    };
    return (
        <form class="schema" onSubmit={save}>
            <h1>{props.group.key}</h1>
            <For each={Object.entries(resolve(root, defs).properties ?? {})}>
                {([name, raw]) => {
                    const s = resolve(raw, defs);
                    const set = (v: unknown) => setValue((d) => { d[name] = v; });
                    return (
                        <label>
                            {name}
                            <Switch fallback={<textarea rows={3} value={JSON.stringify(value[name])} onChange={(e) => set(JSON.parse(e.currentTarget.value))} />}>
                                <Match when={s.enum}>
                                    <select value={String(value[name])} onChange={(e) => set(e.currentTarget.value)}>
                                        <For each={s.enum!}>{(o) => <option value={String(o)}>{String(o)}</option>}</For>
                                    </select>
                                </Match>
                                <Match when={s.type === 'boolean'}>
                                    <input type="checkbox" checked={!!value[name]} onChange={(e) => set(e.currentTarget.checked)} />
                                </Match>
                                <Match when={s.type === 'integer' || s.type === 'number'}>
                                    <input type="number" min={s.minimum} max={s.maximum} value={value[name] ?? ''} onInput={(e) => set(e.currentTarget.valueAsNumber)} />
                                </Match>
                                <Match when={s.type === 'string'}>
                                    <input type="text" value={value[name] ?? ''} onInput={(e) => set(e.currentTarget.value)} />
                                </Match>
                            </Switch>
                            <Show when={s.description}><small>{s.description}</small></Show>
                        </label>
                    );
                }}
            </For>
            <button type="submit">Save</button> <span>{status()}</span>
        </form>
    );
}
