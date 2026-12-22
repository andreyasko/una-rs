/**
 * Studio > Agents (`studio.configuration`): the agents module's admin
 * routes, as two tabs.
 *
 * - Agents (`listAgents`, `createAgent`, `updateAgent`, `deleteAgent`):
 *   each with what sets it off (people chatting, an event, a schedule, a
 *   webhook), its provider, whether it is on and when it last ran; made and
 *   changed in a dialog (its instructions, tools from `listAgentTools`, the
 *   roles that may chat with it, its limits), run now with what it should
 *   hear (`runAgent`), and its runs listed (`listAgentRuns`, ten at a time).
 *   A webhook agent's key is issued here (`issueAgentWebhookKey`) and
 *   shown once, with the address to call: it replaces the last one, so
 *   that is asked first, and nothing keeps it after the dialog closes.
 * - Providers (`listAgentProviders`, `createAgentProvider`,
 *   `updateAgentProvider`, `deleteAgentProvider`): the model each runs,
 *   whether a key is stored (never shown again), and how many agents use
 *   it; una-rs refuses to delete one in use (`provider_in_use`).
 *
 * The writes that carry a key (a provider's, the webhook's) are the ones
 * the API marks `x-una-secret`: the client sends them without an
 * Idempotency-Key and never again by itself (api.ts, `UNKEYED`), so a
 * second provider isn't made by a retry; the viewer presses again.
 */
import { createSignal, For, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { send } from '../app/send';
import { catalog, t } from '../app/i18n';
import { notify } from '../app/notify';
import { fieldText } from '../app/problems';
import { me } from '../app/session';
import { Prompt } from '../ui/dialog';
import { ChoiceControl } from '../ui/form-controls';
import { Orb } from '../ui/orb';
import { Tabs } from '../ui/tabs';
import { may } from './access';
import { ManageActions, ManageThumb, type ManageAction } from './manage';
import { focusInvalid, FormDialog, TextField } from './dialogs';
import { load, ProblemNote, Waiting, when } from './load';
import { parseNumber } from './numbers';
import { AgentsOversight } from './oversight';

type Agent = Schemas['AgentInfo'];
type Provider = Schemas['AgentProvider'];
type Tool = Schemas['ToolInfo'];
type Run = Schemas['RunInfo'];
type Role = Schemas['RoleInfo'];
type Trigger = Schemas['Trigger'];

const TRIGGERS: Trigger[] = ['chat', 'event', 'schedule', 'webhook'];
const EFFORTS = ['low', 'medium', 'high', 'xhigh', 'max'];
const i18nLocale = () => catalog()?.locale ?? 'en';

export function Agents(): JSX.Element {
    const providers = load(() => get<Provider[]>('/admin/agents/providers'));
    const tabs = () => [
        ...(may(me(), 'getAgentsOversight')
            ? [{ value: 'oversight', label: t('web.studio.oversight.tab'), panel: () => <AgentsOversight /> }]
            : []),
        { value: 'agents', label: t('web.studio.agents.agents'), panel: () => <AgentList providers={providers} /> },
        { value: 'providers', label: t('web.studio.agents.providers'), panel: () => <ProviderList providers={providers} /> },
    ];
    return (
        <div class="card">
            <Tabs label={t('web.studio.area.agents')} tabs={tabs()} />
        </div>
    );
}

/** A dialog's numbers: each read as typed, or why not, by field. */
function numbers(form: FormData, fields: Record<string, { min: number; max: number }>) {
    const values: Record<string, number> = {};
    const problems: Record<string, string> = {};
    for (const [name, rule] of Object.entries(fields)) {
        const parsed = parseNumber(String(form.get(name) ?? ''), { integer: true, ...rule });
        if (parsed.value === undefined) problems[name] = t(parsed.error);
        else values[name] = parsed.value;
    }
    return { values, problems };
}

function AgentList(props: { providers: ReturnType<typeof load<Provider[]>> }): JSX.Element {
    const agents = load(() => get<Agent[]>('/admin/agents'));
    const tools = load(() => get<Tool[]>('/admin/agents/tools'));
    const roles = may(me(), 'listRoles') ? load(() => get<Role[]>('/admin/roles')) : null;
    const [editing, setEditing] = createSignal<Agent | 'new' | null>(null);
    const [deleting, setDeleting] = createSignal<Agent | null>(null);
    const [running, setRunning] = createSignal<Agent | null>(null);
    const [keyFor, setKeyFor] = createSignal<Agent | null>(null);
    const [key, setKey] = createSignal<Schemas['WebhookKey'] | null>(null);
    const [runsOf, setRunsOf] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [local, setLocal] = createSignal<Record<string, string>>({});
    const [trigger, setTrigger] = createSignal<Trigger>('chat');
    const [provider, setProvider] = createSignal('');
    const current = () => {
        const a = editing();
        return a && a !== 'new' ? a : null;
    };
    const fieldError = (name: string) => local()[name] ?? fieldText(error(), name);
    const close = () => {
        setEditing(null);
        setDeleting(null);
        setRunning(null);
        setKeyFor(null);
        setError(null);
        setLocal({});
    };
    const providerName = (id: string) => props.providers.data()?.find((p) => p.id === id)?.name ?? id;
    const run = async (ui: string, change: () => Promise<unknown>, done: string, after?: () => void) => {
        setBusy(true);
        setError(null);
        try {
            await change();
            await agents.reload();
            close();
            after?.();
            notify({ title: done, kind: 'success' });
        } catch (e) {
            setError(e);
            focusInvalid(ui);
        } finally {
            setBusy(false);
        }
    };
    const open = (a: Agent | 'new') => {
        setTrigger(a === 'new' ? 'chat' : a.trigger);
        setProvider(a === 'new' ? (props.providers.data()?.[0]?.id ?? '') : a.provider_id);
        setEditing(a);
    };
    const save = (form: FormData) => {
        const text = (name: string) => String(form.get(name) ?? '');
        const { values, problems } = numbers(form, { max_turns: { min: 1, max: 500 }, max_input_chars: { min: 100, max: 100_000 }, max_steps: { min: 1, max: 50 } });
        setLocal(problems);
        if (Object.keys(problems).length > 0) return focusInvalid('agent-form');
        const t2 = text('trigger') as Trigger;
        const body = {
            name: text('name').trim(),
            description: text('description'),
            provider_id: text('provider_id'),
            instructions: text('instructions'),
            trigger: t2,
            event_type: t2 === 'event' ? text('event_type').trim() || null : null,
            schedule: t2 === 'schedule' ? text('schedule').trim() || null : null,
            tools: form.getAll('tool').map(String),
            chat_roles: form.getAll('chat_role').map(String),
            ...values,
            active: form.get('active') === 'on',
        };
        const a = editing();
        void run('agent-form', () => (a === 'new' ? send('POST', '/admin/agents', body) : send('PATCH', `/admin/agents/${encodeURIComponent((a as Agent).id)}`, body)), t('web.saved'));
    };
    const issueKey = () => {
        const a = keyFor();
        if (!a) return;
        setBusy(true);
        setError(null);
        // Marked x-una-secret: sent without a key, never again by itself.
        void send<Schemas['WebhookKey']>('POST', `/admin/agents/${encodeURIComponent(a.id)}/webhook-key`)
            .then((k) => {
                setKeyFor(null);
                setKey(k);
                void agents.reload();
            })
            .catch(setError)
            .finally(() => setBusy(false));
    };
    return (
        <Waiting loaded={agents}>
            <div class="stack" data-ui="agent-list">
                <div class="toolbar">
                    <p class="muted grow">{t('web.studio.agents.agents_about')}</p>
                    <Show when={may(me(), 'createAgent')}>
                        <button type="button" class="button primary small" data-ui="agent-new" aria-disabled={!(props.providers.data() ?? []).length ? 'true' : undefined} aria-describedby="agent-needs-provider" onClick={() => (props.providers.data() ?? []).length && open('new')}>
                            {t('web.studio.agents.new_agent')}
                        </button>
                    </Show>
                </div>
                <Show when={!(props.providers.data() ?? []).length}>
                    <p class="notice" id="agent-needs-provider" role="note">
                        {t('web.studio.agents.needs_provider')}
                    </p>
                </Show>
                <Show when={(agents.data() ?? []).length > 0} fallback={<p class="muted">{t('web.studio.agents.no_agents')}</p>}>
                    <ul class="agent-list">
                        <For each={agents.data() ?? []}>
                            {(a) => (
                                <li class="agent card" data-ui="agent" data-agent={a.name}>
                                    <div class="module-head">
                                        <h3 class="module-name">{a.name}</h3>
                                        <span class={`chip${a.active ? '' : ' warn'}`}>{a.active ? t('web.studio.agents.on') : t('web.studio.agents.off')}</span>
                                        <span class="chip">{t(`web.studio.agents.trigger.${a.trigger}`)}</span>
                                        <Show when={a.trigger === 'webhook'}>
                                            <span class="chip">{a.has_webhook_key ? t('web.studio.agents.has_key') : t('web.studio.agents.no_key')}</span>
                                        </Show>
                                    </div>
                                    <Show when={a.description}>
                                        <p>{a.description}</p>
                                    </Show>
                                    <p class="muted">
                                        {t('web.studio.agents.runs_on', { provider: providerName(a.provider_id) })}
                                        {' · '}
                                        {a.last_run_at ? t('web.studio.agents.last_run', { date: when(a.last_run_at, i18nLocale()) }) : t('web.studio.agents.never_ran')}
                                        <Show when={a.trigger === 'event' && a.event_type}> · <code>{a.event_type}</code></Show>
                                        <Show when={a.trigger === 'schedule' && a.schedule}> · <code>{a.schedule}</code></Show>
                                    </p>
                                    <div class="actions start">
                                        <Show when={may(me(), 'updateAgent')}>
                                            <button type="button" class="button small" data-ui="agent-edit" aria-label={t('web.studio.agents.edit_named', { agent: a.name })} onClick={() => open(a)}>
                                                {t('web.studio.roles.edit')}
                                            </button>
                                        </Show>
                                        <Show when={may(me(), 'runAgent')}>
                                            <button type="button" class="button small" data-ui="agent-run" onClick={() => setRunning(a)}>
                                                {t('web.studio.agents.run')}
                                            </button>
                                        </Show>
                                        <Show when={may(me(), 'listAgentRuns')}>
                                            <button type="button" class="button small" data-ui="agent-runs" aria-expanded={runsOf() === a.id ? 'true' : 'false'} onClick={() => setRunsOf(runsOf() === a.id ? null : a.id)}>
                                                {t('web.studio.agents.runs')}
                                            </button>
                                        </Show>
                                        <Show when={a.trigger === 'webhook' && may(me(), 'issueAgentWebhookKey')}>
                                            <button type="button" class="button small" data-ui="agent-key" onClick={() => setKeyFor(a)}>
                                                {a.has_webhook_key ? t('web.studio.agents.new_key') : t('web.studio.agents.issue_key')}
                                            </button>
                                        </Show>
                                        <Show when={may(me(), 'deleteAgent')}>
                                            <button type="button" class="button small" data-ui="agent-delete" aria-label={t('web.studio.agents.delete_named', { agent: a.name })} onClick={() => setDeleting(a)}>
                                                {t('web.studio.roles.delete')}
                                            </button>
                                        </Show>
                                    </div>
                                    <Show when={runsOf() === a.id}>
                                        <Runs agent={a} />
                                    </Show>
                                </li>
                            )}
                        </For>
                    </ul>
                </Show>
            </div>
            <FormDialog
                open={editing() !== null}
                title={editing() === 'new' ? t('web.studio.agents.new_agent') : t('web.studio.agents.edit_named', { agent: current()?.name ?? '' })}
                submit={editing() === 'new' ? t('web.studio.roles.create') : t('web.save')}
                busy={busy()}
                error={error()}
                onSubmit={save}
                onClose={close}
                ui="agent-form"
            >
                <TextField name="name" label={t('web.studio.agents.name')} value={current()?.name} required maxlength={100} error={fieldError('name')} />
                <TextField name="description" label={t('web.studio.agents.description')} value={current()?.description} maxlength={1000} error={fieldError('description')} />
                <ChoiceControl
                    id="agent-provider"
                    name="provider_id"
                    ui="agent-provider"
                    label={t('web.studio.agents.provider')}
                    required
                    choices={(props.providers.data() ?? []).map((p) => ({ value: p.id, label: `${p.name} · ${p.model}` }))}
                    value={provider()}
                    onChange={setProvider}
                    error={fieldError('provider_id')}
                />
                <label class="ui-field">
                    <span class="ui-label">{t('web.studio.agents.instructions')}</span>
                    <textarea class="ui-input" name="instructions" rows={6} maxlength={20000} ref={(el: HTMLTextAreaElement) => (el.value = current()?.instructions ?? '')} aria-invalid={fieldError('instructions') ? 'true' : undefined} />
                    <span class="ui-help">{t('web.studio.agents.instructions_help')}</span>
                </label>
                <ChoiceControl
                    id="agent-trigger"
                    name="trigger"
                    ui="agent-trigger"
                    label={t('web.studio.agents.trigger')}
                    required
                    choices={TRIGGERS.map((x) => ({ value: x, label: t(`web.studio.agents.trigger.${x}`) }))}
                    value={trigger()}
                    onChange={(x) => setTrigger(x as Trigger)}
                />
                <Show when={trigger() === 'event'}>
                    <TextField name="event_type" label={t('web.studio.agents.event')} help={t('web.studio.agents.event_help')} value={current()?.event_type ?? ''} required maxlength={100} error={fieldError('event_type')} />
                </Show>
                <Show when={trigger() === 'schedule'}>
                    <TextField name="schedule" label={t('web.studio.agents.schedule')} help={t('web.studio.agents.schedule_help')} value={current()?.schedule ?? ''} required maxlength={100} error={fieldError('schedule')} />
                </Show>
                <fieldset class="setting-group">
                    <legend>{t('web.studio.agents.tools')}</legend>
                    <Show when={fieldError('tools')}>
                        <span class="field-error" data-ui="field-error">
                            {fieldError('tools')}
                        </span>
                    </Show>
                    <For each={tools.data() ?? []}>
                        {(tool) => (
                            <label class="check block">
                                <input type="checkbox" name="tool" value={tool.name} checked={!!current()?.tools.includes(tool.name)} />
                                <code>{tool.name}</code>{' '}
                                <span class={tool.severity === 'high' || tool.severity === 'critical' ? 'chip warn' : 'chip'}>
                                    {t(`web.studio.oversight.severity.${tool.severity}`)}
                                </span>{' '}
                                <span class="muted">{tool.description}</span>
                            </label>
                        )}
                    </For>
                </fieldset>
                <Show when={trigger() === 'chat' && roles}>
                    <fieldset class="setting-group">
                        <legend>{t('web.studio.agents.chat_roles')}</legend>
                        <span class="ui-help">{t('web.studio.agents.chat_roles_help')}</span>
                        <div class="checks">
                            <For each={roles!.data() ?? []}>
                                {(r) => (
                                    <label class="check">
                                        <input type="checkbox" name="chat_role" value={r.key} checked={!!current()?.chat_roles.includes(r.key)} />
                                        {r.title}
                                    </label>
                                )}
                            </For>
                        </div>
                    </fieldset>
                </Show>
                <div class="field-row">
                    <TextField name="max_turns" label={t('web.studio.agents.max_turns')} value={String(current()?.max_turns ?? 30)} inputmode="numeric" error={fieldError('max_turns')} />
                    <TextField name="max_input_chars" label={t('web.studio.agents.max_input_chars')} value={String(current()?.max_input_chars ?? 4000)} inputmode="numeric" error={fieldError('max_input_chars')} />
                    <TextField name="max_steps" label={t('web.studio.agents.max_steps')} value={String(current()?.max_steps ?? 8)} inputmode="numeric" error={fieldError('max_steps')} />
                </div>
                <label class="ui-field inline">
                    <input type="checkbox" role="switch" class="ui-switch" name="active" checked={current()?.active ?? false} />
                    <span class="ui-label">{t('web.studio.agents.active')}</span>
                    <span class="ui-help">{t('web.studio.agents.active_help')}</span>
                </label>
            </FormDialog>
            <FormDialog
                open={running() !== null}
                title={t('web.studio.agents.run_named', { agent: running()?.name ?? '' })}
                submit={t('web.studio.agents.run')}
                busy={busy()}
                error={error()}
                onSubmit={(form) => {
                    const a = running();
                    if (a) void run('agent-run-form', () => send('POST', `/admin/agents/${encodeURIComponent(a.id)}/run`, { input: String(form.get('input') ?? '') }), t('web.studio.agents.started'), () => setRunsOf(a.id));
                }}
                onClose={close}
                ui="agent-run-form"
            >
                <TextField name="input" label={t('web.studio.agents.input')} help={t('web.studio.agents.input_help')} maxlength={4000} error={fieldError('input')} />
            </FormDialog>
            <FormDialog
                open={keyFor() !== null}
                title={keyFor()?.has_webhook_key ? t('web.studio.agents.new_key') : t('web.studio.agents.issue_key')}
                description={keyFor()?.has_webhook_key ? t('web.studio.agents.new_key_sure') : t('web.studio.agents.issue_key_about')}
                submit={keyFor()?.has_webhook_key ? t('web.studio.agents.new_key') : t('web.studio.agents.issue_key')}
                danger={!!keyFor()?.has_webhook_key}
                busy={busy()}
                error={error()}
                onSubmit={issueKey}
                onClose={close}
                ui="agent-key-form"
            >
                <></>
            </FormDialog>
            <Prompt open={key() !== null} title={t('web.studio.agents.key_title')} description={t('web.studio.agents.key_once')} closeLabel={t('web.close')} onDismiss={() => setKey(null)}>
                <Show when={key()}>
                    {(k) => (
                        <div class="stack" data-ui="agent-key-shown">
                            <label class="ui-field">
                                <span class="ui-label">{t('web.studio.agents.key')}</span>
                                <input class="ui-input code" readonly value={k().key} data-ui="agent-key-value" onFocus={(e) => e.currentTarget.select()} />
                            </label>
                            <label class="ui-field">
                                <span class="ui-label">{t('web.studio.agents.key_url')}</span>
                                <input class="ui-input code" readonly value={k().url} onFocus={(e) => e.currentTarget.select()} />
                                <span class="ui-help">{t('web.studio.agents.key_how')}</span>
                            </label>
                            <div class="actions">
                                <button
                                    type="button"
                                    class="button"
                                    onClick={() =>
                                        void navigator.clipboard?.writeText(k().key).then(
                                            () => notify({ title: t('web.studio.agents.copied'), kind: 'success' }),
                                            () => notify({ title: t('web.studio.agents.copy_failed'), kind: 'error' }),
                                        )
                                    }
                                >
                                    {t('web.studio.agents.copy')}
                                </button>
                                <button type="button" class="button primary" data-ui="agent-key-done" onClick={() => setKey(null)}>
                                    {t('web.studio.agents.key_done')}
                                </button>
                            </div>
                        </div>
                    )}
                </Show>
            </Prompt>
            <FormDialog
                open={deleting() !== null}
                title={t('web.studio.agents.delete_named', { agent: deleting()?.name ?? '' })}
                description={t('web.studio.agents.delete_sure')}
                submit={t('web.studio.roles.delete')}
                danger
                busy={busy()}
                error={error()}
                onSubmit={() => {
                    const a = deleting();
                    if (a) void run('agent-delete-form', () => send('DELETE', `/admin/agents/${encodeURIComponent(a.id)}`), t('web.studio.agents.deleted'));
                }}
                onClose={close}
                ui="agent-delete-form"
            >
                <></>
            </FormDialog>
        </Waiting>
    );
}

/** How often a run still going is looked at again. */
const RECHECK_MS = 4000;

/** An agent's runs, newest first, ten at a time. */
function Runs(props: { agent: Agent }): JSX.Element {
    const [items, setItems] = createSignal<Run[]>([]);
    const [cursor, setCursor] = createSignal<string | null>(null);
    const [error, setError] = createSignal<unknown>(null);
    const [loading, setLoading] = createSignal(true);
    const more = async (after: string | null) => {
        setLoading(true);
        try {
            const page = await get<Schemas['Page_RunInfo']>(`/admin/agents/${encodeURIComponent(props.agent.id)}/runs?limit=10${after ? `&cursor=${encodeURIComponent(after)}` : ''}`);
            setItems([...(after ? items() : []), ...page.items]);
            setCursor(page.next_cursor);
            setError(null);
        } catch (e) {
            setError(e);
        } finally {
            setLoading(false);
        }
        recheck();
    };
    // A run still going is read again every few seconds until it ends, so its status, and the orb beside it,
    // stay true: runs aren't in the sync stream.
    let alive = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    onCleanup(() => {
        alive = false;
        clearTimeout(timer);
    });
    const recheck = () => {
        clearTimeout(timer);
        if (alive && items().some((r) => r.status === 'running')) timer = setTimeout(() => void refresh(), RECHECK_MS);
    };
    const refresh = async () => {
        try {
            const page = await get<Schemas['Page_RunInfo']>(`/admin/agents/${encodeURIComponent(props.agent.id)}/runs?limit=10`);
            if (!alive) return;
            const fresh = new Map(page.items.map((r) => [r.id, r]));
            const known = new Set(items().map((r) => r.id));
            setItems([...page.items.filter((r) => !known.has(r.id)), ...items().map((r) => fresh.get(r.id) ?? r)]);
        } catch {
            // Looked at again on the next round.
        }
        recheck();
    };
    queueMicrotask(() => void more(null));
    return (
        <div class="runs" data-ui="agent-run-list">
            <ProblemNote error={error()} />
            <Show when={!loading() || items().length > 0} fallback={<p class="muted">{t('web.pending')}</p>}>
                <Show when={items().length > 0} fallback={<p class="muted">{t('web.studio.agents.no_runs')}</p>}>
                    <ol class="rows">
                        <For each={items()}>
                            {(r) => (
                                <li class="row run" data-ui="agent-run-row" data-status={r.status}>
                                    <span class={`chip${r.status === 'failed' ? ' warn' : ''}`}>
                                        <Show when={r.status === 'running'}>
                                            <Orb state="working" size={16} />
                                        </Show>
                                        {t(`web.studio.agents.status.${r.status}`)}
                                    </span>
                                    <span class="muted">{when(r.started_at, i18nLocale())}</span>
                                    <span class="muted">{t(`web.studio.agents.trigger.${r.trigger}`)}</span>
                                    <span class="muted">{t('web.studio.agents.tokens', { input: r.input_tokens, output: r.output_tokens })}</span>
                                    <Show when={r.output}>
                                        <p class="run-output">{r.output.length > 400 ? `${r.output.slice(0, 400)}…` : r.output}</p>
                                    </Show>
                                    <Show when={r.error}>
                                        <p class="form-error">{r.error}</p>
                                    </Show>
                                </li>
                            )}
                        </For>
                    </ol>
                </Show>
                <Show when={cursor()}>
                    <button type="button" class="button small" aria-disabled={loading() ? 'true' : undefined} onClick={() => !loading() && void more(cursor())}>
                        {t('web.studio.agents.older_runs')}
                    </button>
                </Show>
            </Show>
        </div>
    );
}

function ProviderList(props: { providers: ReturnType<typeof load<Provider[]>> }): JSX.Element {
    const providers = props.providers;
    const [editing, setEditing] = createSignal<Provider | 'new' | null>(null);
    const [deleting, setDeleting] = createSignal<Provider | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [local, setLocal] = createSignal<Record<string, string>>({});
    const [kind, setKind] = createSignal<Schemas['ProviderKind']>('anthropic');
    const [effort, setEffort] = createSignal('');
    const current = () => {
        const p = editing();
        return p && p !== 'new' ? p : null;
    };
    const fieldError = (name: string) => local()[name] ?? fieldText(error(), name);
    const close = () => {
        setEditing(null);
        setDeleting(null);
        setError(null);
        setLocal({});
    };
    const run = async (ui: string, change: () => Promise<unknown>, done: string) => {
        setBusy(true);
        setError(null);
        try {
            await change();
            await providers.reload();
            close();
            notify({ title: done, kind: 'success' });
        } catch (e) {
            setError(e);
            focusInvalid(ui);
        } finally {
            setBusy(false);
        }
    };
    const save = (form: FormData) => {
        const text = (name: string) => String(form.get(name) ?? '').trim();
        const { values, problems } = numbers(form, { max_tokens: { min: 256, max: 128_000 } });
        setLocal(problems);
        if (Object.keys(problems).length > 0) return focusInvalid('provider-form');
        const p = editing();
        const key = String(form.get('api_key') ?? '');
        // The key field is emptied at once: the key lives only in the request.
        const field = document.querySelector<HTMLInputElement>('[data-ui="provider-form"] input[name=api_key]');
        if (field) field.value = '';
        const common = { name: text('name'), base_url: text('base_url') || null, model: text('model'), effort: text('effort') || null, max_tokens: values.max_tokens, active: form.get('active') === 'on' };
        if (p === 'new') {
            void run('provider-form', () => send('POST', '/admin/agents/providers', { ...common, kind: text('kind'), api_key: key || null }), t('web.saved'));
        } else {
            const changes: Record<string, unknown> = { ...common };
            if (form.get('remove_key') === 'on') changes.api_key = '';
            else if (key) changes.api_key = key;
            void run('provider-form', () => send('PATCH', `/admin/agents/providers/${encodeURIComponent((p as Provider).id)}`, changes), t('web.saved'));
        }
    };
    return (
        <Waiting loaded={providers}>
            <div class="stack" data-ui="provider-list">
                <div class="toolbar">
                    <p class="muted grow">{t('web.studio.agents.providers_about')}</p>
                    <Show when={may(me(), 'createAgentProvider')}>
                        <button
                            type="button"
                            class="button primary small"
                            data-ui="provider-new"
                            onClick={() => {
                                setKind('anthropic');
                                setEffort('');
                                setEditing('new');
                            }}
                        >
                            {t('web.studio.agents.new_provider')}
                        </button>
                    </Show>
                </div>
                <Show when={(providers.data() ?? []).length > 0} fallback={<p class="muted">{t('web.studio.agents.no_providers')}</p>}>
                    <div class="manage-wrap">
                        <div class="table-scroll">
                            <table class="table manage-table" data-ui="providers-table">
                                <thead>
                                    <tr>
                                        <th scope="col">{t('web.studio.agents.name')}</th>
                                        <th scope="col">{t('web.studio.agents.model')}</th>
                                        <th scope="col">{t('web.studio.agents.key')}</th>
                                        <th scope="col" class="num">{t('web.studio.agents.used_by')}</th>
                                        <th scope="col" class="end">
                                            <span class="visually-hidden">{t('web.studio.roles.actions')}</span>
                                        </th>
                                    </tr>
                                </thead>
                                <tbody>
                                    <For each={providers.data() ?? []}>
                                        {(p) => {
                                            const actions = (): ManageAction[] => {
                                                const out: ManageAction[] = [];
                                                if (may(me(), 'updateAgentProvider')) {
                                                    out.push({
                                                        id: 'edit',
                                                        label: t('web.studio.agents.edit_named', { agent: p.name }),
                                                        icon: 'edit',
                                                        ui: 'provider-edit',
                                                        onClick: () => {
                                                            setKind(p.kind);
                                                            setEffort(p.effort ?? '');
                                                            setEditing(p);
                                                        },
                                                    });
                                                }
                                                if (may(me(), 'deleteAgentProvider')) {
                                                    out.push({
                                                        id: 'delete',
                                                        label: t('web.studio.agents.delete_named', { agent: p.name }),
                                                        icon: 'delete',
                                                        danger: true,
                                                        ui: 'provider-delete',
                                                        onClick: () => setDeleting(p),
                                                    });
                                                }
                                                return out;
                                            };
                                            return (
                                                <tr data-provider={p.name}>
                                                    <th scope="row" class="manage-primary-cell">
                                                        <div class="manage-cell-main">
                                                            <ManageThumb name={p.name} category="agents" />
                                                            <div class="manage-copy">
                                                                <div class="manage-title">{p.name}</div>
                                                                <div class="manage-sub">
                                                                    <span class="chips">
                                                                        <span class="u-pill accent">{t(`web.studio.agents.kind.${p.kind}`)}</span>
                                                                        <Show when={!p.active}>
                                                                            <span class="u-pill warn">{t('web.studio.agents.off')}</span>
                                                                        </Show>
                                                                    </span>
                                                                    <Show when={p.base_url}>
                                                                        {' '}
                                                                        <code class="wrap">{p.base_url}</code>
                                                                    </Show>
                                                                </div>
                                                            </div>
                                                        </div>
                                                    </th>
                                                    <td data-label={t('web.studio.agents.model')}>
                                                        <code class="wrap">{p.model}</code>
                                                        <Show when={p.effort}>
                                                            <span class="muted block">{t('web.studio.agents.effort_is', { effort: p.effort! })}</span>
                                                        </Show>
                                                    </td>
                                                    <td data-label={t('web.studio.agents.key')}>
                                                        <span class={p.has_key ? 'u-pill ok' : 'u-pill'}>
                                                            {p.has_key ? t('web.studio.agents.key_stored') : t('web.studio.agents.no_key')}
                                                        </span>
                                                    </td>
                                                    <td class="num" data-label={t('web.studio.agents.used_by')}>{p.agents}</td>
                                                    <td class="end manage-actions-cell">
                                                        <ManageActions actions={actions()} subject={p.name} />
                                                    </td>
                                                </tr>
                                            );
                                        }}
                                    </For>
                                </tbody>
                            </table>
                        </div>
                    </div>
                </Show>
            </div>
            <FormDialog
                open={editing() !== null}
                title={editing() === 'new' ? t('web.studio.agents.new_provider') : t('web.studio.agents.edit_named', { agent: current()?.name ?? '' })}
                submit={editing() === 'new' ? t('web.studio.roles.create') : t('web.save')}
                busy={busy()}
                error={error()}
                onSubmit={save}
                onClose={close}
                ui="provider-form"
            >
                <TextField name="name" label={t('web.studio.agents.name')} value={current()?.name} required maxlength={100} error={fieldError('name')} />
                <Show when={editing() === 'new'}>
                    <ChoiceControl
                        id="provider-kind"
                        name="kind"
                        ui="provider-kind"
                        label={t('web.studio.agents.kind')}
                        required
                        choices={[
                            { value: 'anthropic', label: t('web.studio.agents.kind.anthropic') },
                            { value: 'openai', label: t('web.studio.agents.kind.openai') },
                            { value: 'scripted', label: t('web.studio.agents.kind.scripted') },
                        ]}
                        value={kind()}
                        onChange={(k) => setKind(k as Schemas['ProviderKind'])}
                    />
                </Show>
                <TextField name="model" label={t('web.studio.agents.model')} help={kind() === 'anthropic' ? t('web.studio.agents.model_help') : undefined} value={current()?.model ?? (kind() === 'anthropic' ? 'claude-opus-5-5' : '')} required maxlength={100} error={fieldError('model')} />
                <TextField name="base_url" label={t('web.studio.agents.base_url')} help={t('web.studio.agents.base_url_help')} value={current()?.base_url ?? ''} maxlength={500} error={fieldError('base_url')} />
                <div class="ui-field" data-field="api_key">
                    <label class="ui-label" for="provider-key">
                        {t('web.studio.agents.api_key')}
                    </label>
                    <input id="provider-key" class="ui-input" type="password" name="api_key" autocomplete="off" spellcheck={false} aria-describedby="provider-key-help" />
                    <span class="ui-help" id="provider-key-help">
                        {current()?.has_key ? t('web.studio.agents.api_key_keep') : t('web.studio.agents.api_key_help')}
                    </span>
                </div>
                <Show when={current()?.has_key}>
                    <label class="ui-field inline">
                        <input type="checkbox" role="switch" class="ui-switch" name="remove_key" />
                        <span class="ui-label">{t('web.studio.agents.remove_key')}</span>
                    </label>
                </Show>
                <div class="field-row">
                    <Show when={kind() === 'anthropic'}>
                        <ChoiceControl
                            id="provider-effort"
                            name="effort"
                            ui="provider-effort"
                            label={t('web.studio.agents.effort')}
                            none={t('web.studio.agents.effort_default')}
                            choices={EFFORTS.map((e) => ({ value: e, label: t(`web.studio.agents.effort.${e}`) }))}
                            value={effort()}
                            onChange={setEffort}
                        />
                    </Show>
                    <TextField name="max_tokens" label={t('web.studio.agents.max_tokens')} value={String(current()?.max_tokens ?? 16000)} inputmode="numeric" error={fieldError('max_tokens')} />
                </div>
                <label class="ui-field inline">
                    <input type="checkbox" role="switch" class="ui-switch" name="active" checked={current()?.active ?? true} />
                    <span class="ui-label">{t('web.studio.agents.provider_active')}</span>
                </label>
            </FormDialog>
            <FormDialog
                open={deleting() !== null}
                title={t('web.studio.agents.delete_named', { agent: deleting()?.name ?? '' })}
                description={deleting() && deleting()!.agents > 0 ? t('web.studio.agents.provider_used', { count: deleting()!.agents }) : t('web.studio.agents.delete_provider_sure')}
                submit={t('web.studio.roles.delete')}
                danger
                busy={busy()}
                error={error()}
                onSubmit={() => {
                    const p = deleting();
                    if (p) void run('provider-delete-form', () => send('DELETE', `/admin/agents/providers/${encodeURIComponent(p.id)}`), t('web.studio.agents.deleted'));
                }}
                onClose={close}
                ui="provider-delete-form"
            >
                <></>
            </FormDialog>
        </Waiting>
    );
}

