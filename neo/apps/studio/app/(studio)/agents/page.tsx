'use client';

import { Bot, Plug } from 'lucide-static';
import { useState, type FormEvent } from 'react';
import { AppFrame } from '@/components/app-frame';
import { LoadError } from '@/components/load-error';
import { Button, Card, Field, Input, Loading, Notice, PageHeader, Select, Switch, Textarea, Time } from '@/components/ui';
import { api, describe, fieldErrors, type Schema } from '@/lib/api';
import { useConfirmed } from '@/lib/confirm';
import { useTopic } from '@/lib/live';
import { useLoad } from '@/lib/use-load';

type Agent = Schema<'AgentInfo'>;
type Provider = Schema<'AgentProvider'>;
type Trigger = Schema<'Trigger'>;

const SECTIONS = [
    { id: 'agents', title: 'Agents', icon: Bot },
    { id: 'providers', title: 'AI providers', icon: Plug },
];

const TRIGGERS: { value: Trigger; label: string; hint: string }[] = [
    { value: 'chat', label: 'Chat', hint: 'People chat with it on its page or in a chat block.' },
    { value: 'event', label: 'Event', hint: 'Something on the site sets it off, such as content.item_published (anything published) or content.item_published.post (posts only).' },
    { value: 'schedule', label: 'Schedule', hint: 'It runs on a cron schedule, six fields, seconds first.' },
    { value: 'webhook', label: 'Webhook', hint: 'Another service calls it with a key.' },
];

/** AI agents, as UNA's Agents app: agents with their triggers and tools, and the providers they use. */
export default function AgentsPage() {
    const [section, setSection] = useState('agents');
    return (
        <AppFrame label="Agents sections" sections={SECTIONS} current={section} onSelect={setSection}>
            {section === 'agents' ? <Agents /> : <Providers />}
        </AppFrame>
    );
}

function Agents() {
    const agents = useLoad(() => api.GET('/api/v1/admin/agents'));
    const providers = useLoad(() => api.GET('/api/v1/admin/agents/providers'));
    const [open, setOpen] = useState<string | null>(null);
    const [adding, setAdding] = useState(false);
    if (agents.error || providers.error) return <LoadError error={agents.error ?? providers.error} />;
    if (!agents.data || !providers.data) return <Loading />;
    const done = async () => {
        setAdding(false);
        await agents.reload();
    };
    return (
        <>
            <PageHeader
                title="Agents"
                description="Each agent is its own profile and acts through the site's API: it can do what that profile may, and every run is logged."
                actions={<Button tone="primary" onClick={() => setAdding(!adding)} disabled={!providers.data.length}>{adding ? 'Cancel' : 'New agent'}</Button>}
            />
            {!providers.data.length && <Notice>Add an AI provider first.</Notice>}
            <div className="space-y-3">
                {adding && (
                    <Card>
                        <AgentForm providers={providers.data} onDone={done} />
                    </Card>
                )}
                {agents.data.map((agent) => (
                    <Card key={agent.id} className="space-y-3">
                        <button type="button" onClick={() => setOpen(open === agent.id ? null : agent.id)} className="flex w-full flex-wrap items-center gap-x-3 gap-y-1 text-left">
                            <span className="font-medium">{agent.name}</span>
                            <span className="rounded bg-bg px-1.5 py-0.5 text-xs">{agent.trigger}</span>
                            {!agent.active && <span className="rounded bg-bg px-1.5 py-0.5 text-xs">off</span>}
                            <span className="text-xs text-muted">{providers.data?.find((p) => p.id === agent.provider_id)?.name}</span>
                            <span className="ml-auto text-xs text-muted tabular-nums">{agent.last_run_at ? `Ran $<Time iso={agent.last_run_at} />` : 'Not run yet'}</span>
                        </button>
                        {agent.description && <p className="text-sm text-muted">{agent.description}</p>}
                        {open === agent.id && (
                            <div className="space-y-6 border-t border-line pt-4">
                                <AgentForm agent={agent} providers={providers.data ?? []} onDone={done} />
                                <Extras agent={agent} onChanged={agents.reload} />
                            </div>
                        )}
                    </Card>
                ))}
                {!agents.data.length && !adding && <p className="text-sm text-muted">No agents yet.</p>}
            </div>
        </>
    );
}

function AgentForm({ agent, providers, onDone }: { agent?: Agent; providers: Provider[]; onDone: () => Promise<void> }) {
    const confirmed = useConfirmed();
    const tools = useLoad(() => api.GET('/api/v1/admin/agents/tools'));
    const roles = useLoad(() => api.GET('/api/v1/admin/roles'));
    const [name, setName] = useState(agent?.name ?? '');
    const [description, setDescription] = useState(agent?.description ?? '');
    const [provider, setProvider] = useState(agent?.provider_id ?? providers[0]?.id ?? '');
    const [trigger, setTrigger] = useState<Trigger>(agent?.trigger ?? 'chat');
    const [eventType, setEventType] = useState(agent?.event_type ?? '');
    const [schedule, setSchedule] = useState(agent?.schedule ?? '0 0 9 * * *');
    const [instructions, setInstructions] = useState(agent?.instructions ?? '');
    const [picked, setPicked] = useState<string[]>(agent?.tools ?? []);
    const [chatRoles, setChatRoles] = useState<string[]>(agent?.chat_roles ?? ['member']);
    const [maxSteps, setMaxSteps] = useState(String(agent?.max_steps ?? 8));
    const [active, setActive] = useState(agent?.active ?? false);
    const [problem, setProblem] = useState<unknown>(null);
    const [busy, setBusy] = useState(false);
    const errors = fieldErrors(problem);
    const toggle = (list: string[], value: string) => (list.includes(value) ? list.filter((v) => v !== value) : [...list, value]);

    const submit = async (event: FormEvent) => {
        event.preventDefault();
        setBusy(true);
        setProblem(null);
        const body = {
            name,
            description,
            provider_id: provider,
            trigger,
            event_type: trigger === 'event' ? eventType.trim() : null,
            schedule: trigger === 'schedule' ? schedule.trim() : null,
            instructions,
            tools: picked,
            chat_roles: chatRoles,
            max_steps: Number(maxSteps) || 8,
            active,
        };
        const { error } = await confirmed(() =>
            agent ? api.PATCH('/api/v1/admin/agents/{id}', { params: { path: { id: agent.id } }, body }) : api.POST('/api/v1/admin/agents', { body }),
        );
        setBusy(false);
        if (error) return setProblem(error);
        await onDone();
    };
    const remove = async () => {
        if (!agent) return;
        setBusy(true);
        const { error } = await confirmed(() => api.DELETE('/api/v1/admin/agents/{id}', { params: { path: { id: agent.id } } }));
        setBusy(false);
        if (error) return setProblem(error);
        await onDone();
    };

    return (
        <form onSubmit={submit} className="space-y-4">
            <div className="grid gap-3 sm:grid-cols-2">
                <Field label="Name" hint="Also its profile's name." error={errors.name}>
                    <Input value={name} onChange={(e) => setName(e.target.value)} required />
                </Field>
                <Field label="AI provider" error={errors.provider_id}>
                    <Select value={provider} onChange={(e) => setProvider(e.target.value)}>
                        {providers.map((p) => (
                            <option key={p.id} value={p.id}>{p.name} ({p.model})</option>
                        ))}
                    </Select>
                </Field>
                <Field label="Set off by" hint={TRIGGERS.find((t) => t.value === trigger)?.hint}>
                    <Select value={trigger} onChange={(e) => setTrigger(e.target.value as Trigger)}>
                        {TRIGGERS.map((t) => (
                            <option key={t.value} value={t.value}>{t.label}</option>
                        ))}
                    </Select>
                </Field>
                {trigger === 'event' && (
                    <Field label="Event" error={errors.event_type}>
                        <Input value={eventType} onChange={(e) => setEventType(e.target.value)} placeholder="content.item_published.post" />
                    </Field>
                )}
                {trigger === 'schedule' && (
                    <Field label="Schedule" error={errors.schedule}>
                        <Input value={schedule} onChange={(e) => setSchedule(e.target.value)} className="font-mono" />
                    </Field>
                )}
                <Field label="Tool rounds per run" error={errors.max_turns}>
                    <Input type="number" min={1} max={50} value={maxSteps} onChange={(e) => setMaxSteps(e.target.value)} />
                </Field>
            </div>
            <Field label="Description">
                <Input value={description} onChange={(e) => setDescription(e.target.value)} />
            </Field>
            <Field label="Instructions" hint="What it does and how. People's messages and tool results never override these." error={errors.instructions}>
                <Textarea rows={6} value={instructions} onChange={(e) => setInstructions(e.target.value)} className="font-sans text-sm" />
            </Field>
            <fieldset className="space-y-2">
                <legend className="text-sm font-medium">Tools</legend>
                {errors.tools && <p className="text-xs text-danger">{errors.tools}</p>}
                <div className="grid gap-2 sm:grid-cols-2">
                    {(tools.data ?? []).map((t) => (
                        <label key={t.name} className="flex items-start gap-2 text-sm">
                            <input type="checkbox" checked={picked.includes(t.name)} onChange={() => setPicked(toggle(picked, t.name))} className="mt-1" />
                            <span>
                                <span className="font-mono text-xs">{t.name}</span>
                                <span className="block text-xs text-muted">{t.description}</span>
                            </span>
                        </label>
                    ))}
                </div>
            </fieldset>
            {trigger === 'chat' && (
                <fieldset className="space-y-2">
                    <legend className="text-sm font-medium">Who can chat with it</legend>
                    <div className="flex flex-wrap gap-3">
                        {(roles.data ?? []).filter((r) => !['guest', 'unconfirmed', 'pending', 'suspended'].includes(r.key)).map((r) => (
                            <label key={r.key} className="flex items-center gap-2 text-sm">
                                <input type="checkbox" checked={chatRoles.includes(r.key)} onChange={() => setChatRoles(toggle(chatRoles, r.key))} />
                                {r.title}
                            </label>
                        ))}
                    </div>
                </fieldset>
            )}
            <div className="flex items-center gap-2 text-sm">
                <Switch checked={active} onChange={setActive} label="On" />
                <span>On</span>
            </div>
            {problem ? <Notice tone="error">{describe(problem)}</Notice> : null}
            <div className="flex gap-2">
                <Button type="submit" tone="primary" disabled={busy}>{agent ? 'Save' : 'Add agent'}</Button>
                {agent && <Button type="button" tone="danger" disabled={busy} onClick={() => void remove()}>Delete</Button>}
            </div>
        </form>
    );
}

/** Trying an agent out, its webhook key and what it did. */
function Extras({ agent, onChanged }: { agent: Agent; onChanged: () => Promise<void> }) {
    const confirmed = useConfirmed();
    const runs = useLoad(() => api.GET('/api/v1/admin/agents/{id}/runs', { params: { path: { id: agent.id }, query: { limit: 20 } } }), [agent.id]);
    // Runs appear and finish by themselves (`queue.agent_runs`).
    useTopic('queue.agent_runs', () => void runs.reload());
    const [input, setInput] = useState('');
    const [note, setNote] = useState('');
    const [key, setKey] = useState<Schema<'WebhookKey'> | null>(null);
    const run = async () => {
        const { error } = await api.POST('/api/v1/admin/agents/{id}/run', { params: { path: { id: agent.id } }, body: { input } });
        setNote(error ? describe(error) : 'Started. Its run appears below.');
    };
    const issue = async () => {
        const { data, error } = await confirmed(() => api.POST('/api/v1/admin/agents/{id}/webhook-key', { params: { path: { id: agent.id } } }));
        if (error) return setNote(describe(error));
        setKey(data ?? null);
        await onChanged();
    };
    return (
        <div className="space-y-4">
            <div className="space-y-2">
                <h3 className="text-sm font-semibold">Try it</h3>
                <div className="flex flex-wrap gap-2">
                    <Input value={input} onChange={(e) => setInput(e.target.value)} placeholder="What it hears; empty: “Do your task now.”" className="max-w-lg" />
                    <Button onClick={() => void run()} disabled={!agent.active}>Run now</Button>
                </div>
                {!agent.active && <p className="text-xs text-muted">Turn it on to run it.</p>}
                {note && <p className="text-xs text-muted">{note}</p>}
            </div>
            {agent.trigger === 'webhook' && (
                <div className="space-y-2">
                    <h3 className="text-sm font-semibold">Webhook</h3>
                    {key ? (
                        <Notice tone="ok">
                            <span className="block">POST {key.url}</span>
                            <span className="block break-all font-mono text-xs">Authorization: Bearer {key.key}</span>
                            <span className="block text-xs">Copy the key now; it isn’t shown again.</span>
                        </Notice>
                    ) : (
                        <Button onClick={() => void issue()}>{agent.has_webhook_key ? 'Replace the key' : 'Issue a key'}</Button>
                    )}
                </div>
            )}
            <div className="space-y-2">
                <h3 className="text-sm font-semibold">Activity</h3>
                {runs.error ? (
                    <LoadError error={runs.error} />
                ) : !runs.data?.items.length ? (
                    <p className="text-sm text-muted">No runs yet.</p>
                ) : (
                    <ul className="divide-y divide-line rounded-xl border border-line">
                        {runs.data.items.map((r) => (
                            <li key={r.id} className="space-y-1 p-3 text-sm">
                                <div className="flex flex-wrap gap-x-3 text-xs text-muted">
                                    <span className={r.status === 'failed' ? 'text-danger' : r.status === 'done' ? 'text-ok' : ''}>{r.status}</span>
                                    <span>{r.trigger}</span>
                                    <span><Time iso={r.started_at} /></span>
                                    <span>{r.input_tokens + r.output_tokens} tokens</span>
                                    {Array.isArray(r.tool_calls) && r.tool_calls.length > 0 && (
                                        <span>{(r.tool_calls as { tool: string; ok: boolean }[]).map((c) => `${c.tool}${c.ok ? '' : ' (failed)'}`).join(', ')}</span>
                                    )}
                                </div>
                                <p className="line-clamp-2 text-muted">{r.input}</p>
                                {r.output && <p className="line-clamp-4 whitespace-pre-wrap">{r.output}</p>}
                                {r.error && <p className="text-xs text-danger">{r.error}</p>}
                            </li>
                        ))}
                    </ul>
                )}
            </div>
        </div>
    );
}

function Providers() {
    const { data, error, loading, reload } = useLoad(() => api.GET('/api/v1/admin/agents/providers'));
    const [open, setOpen] = useState<string | null>(null);
    const [adding, setAdding] = useState(false);
    if (error) return <LoadError error={error} />;
    if (loading && !data) return <Loading />;
    const done = async () => {
        setAdding(false);
        setOpen(null);
        await reload();
    };
    return (
        <>
            <PageHeader
                title="AI providers"
                description="Models agents run on: Claude, or any server that speaks OpenAI’s chat completions (OpenAI, Ollama, Mistral…). Keys are stored encrypted and never shown again."
                actions={<Button tone="primary" onClick={() => setAdding(!adding)}>{adding ? 'Cancel' : 'New provider'}</Button>}
            />
            <div className="space-y-3">
                {adding && (
                    <Card>
                        <ProviderForm onDone={done} />
                    </Card>
                )}
                {(data ?? []).map((p) => (
                    <Card key={p.id} className="space-y-3">
                        <button type="button" onClick={() => setOpen(open === p.id ? null : p.id)} className="flex w-full flex-wrap items-center gap-x-3 text-left">
                            <span className="font-medium">{p.name}</span>
                            <span className="font-mono text-xs text-muted">{p.model}</span>
                            {!p.active && <span className="rounded bg-bg px-1.5 py-0.5 text-xs">off</span>}
                            {!p.has_key && <span className="rounded bg-bg px-1.5 py-0.5 text-xs">no key</span>}
                            <span className="ml-auto text-xs text-muted">{p.agents} {p.agents === 1 ? 'agent' : 'agents'}</span>
                        </button>
                        {open === p.id && <ProviderForm provider={p} onDone={done} />}
                    </Card>
                ))}
                {!data?.length && !adding && <p className="text-sm text-muted">No providers yet.</p>}
            </div>
        </>
    );
}

function ProviderForm({ provider, onDone }: { provider?: Provider; onDone: () => Promise<void> }) {
    const confirmed = useConfirmed();
    const [name, setName] = useState(provider?.name ?? 'Claude');
    const [kind, setKind] = useState<Provider['kind']>(provider?.kind ?? 'anthropic');
    const [baseUrl, setBaseUrl] = useState(provider?.base_url ?? '');
    const [model, setModel] = useState(provider?.model ?? 'claude-opus-5-5');
    const [key, setKey] = useState('');
    const [effort, setEffort] = useState(provider?.effort ?? '');
    const [maxTokens, setMaxTokens] = useState(String(provider?.max_tokens ?? 16000));
    const [active, setActive] = useState(provider?.active ?? true);
    const [problem, setProblem] = useState<unknown>(null);
    const [busy, setBusy] = useState(false);
    const errors = fieldErrors(problem);
    const submit = async (event: FormEvent) => {
        event.preventDefault();
        setBusy(true);
        setProblem(null);
        const common = { name, base_url: baseUrl.trim() || null, model, effort: effort || null, max_tokens: Number(maxTokens) || 16000, active };
        const { error } = await confirmed(() =>
            provider
                ? api.PATCH('/api/v1/admin/agents/providers/{id}', { params: { path: { id: provider.id } }, body: { ...common, ...(key ? { api_key: key } : {}) } })
                : api.POST('/api/v1/admin/agents/providers', { body: { ...common, kind, api_key: key || null } }),
        );
        setBusy(false);
        if (error) return setProblem(error);
        setKey('');
        await onDone();
    };
    const remove = async () => {
        if (!provider) return;
        const { error } = await confirmed(() => api.DELETE('/api/v1/admin/agents/providers/{id}', { params: { path: { id: provider.id } } }));
        if (error) return setProblem(error);
        await onDone();
    };
    return (
        <form onSubmit={submit} className="space-y-4">
            <div className="grid gap-3 sm:grid-cols-2">
                <Field label="Name" error={errors.name}><Input value={name} onChange={(e) => setName(e.target.value)} required /></Field>
                <Field label="Kind">
                    <Select value={kind} disabled={!!provider} onChange={(e) => setKind(e.target.value as Provider['kind'])}>
                        <option value="anthropic">Claude (Anthropic)</option>
                        <option value="openai">OpenAI-compatible</option>
                    </Select>
                </Field>
                <Field label="Model" error={errors.model}><Input value={model} onChange={(e) => setModel(e.target.value)} className="font-mono" required /></Field>
                <Field label="Server URL" hint="Leave empty for the provider’s own API." error={errors.base_url}>
                    <Input value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} placeholder={kind === 'anthropic' ? 'https://api.anthropic.com' : 'https://api.openai.com/v1'} />
                </Field>
                <Field label="API key" hint={provider?.has_key ? 'A key is stored. Type a new one to replace it.' : undefined}>
                    <Input type="password" autoComplete="off" value={key} onChange={(e) => setKey(e.target.value)} />
                </Field>
                <Field label="Effort" hint="How hard Claude thinks; empty: the model’s default." error={errors.effort}>
                    <Select value={effort} onChange={(e) => setEffort(e.target.value)}>
                        <option value="">Default</option>
                        {['low', 'medium', 'high', 'xhigh', 'max'].map((e) => <option key={e} value={e}>{e}</option>)}
                    </Select>
                </Field>
                <Field label="Longest answer, tokens" error={errors.max_tokens}><Input type="number" value={maxTokens} onChange={(e) => setMaxTokens(e.target.value)} /></Field>
            </div>
            <div className="flex items-center gap-2 text-sm">
                <Switch checked={active} onChange={setActive} label="On" />
                <span>On</span>
            </div>
            {problem ? <Notice tone="error">{describe(problem)}</Notice> : null}
            <div className="flex gap-2">
                <Button type="submit" tone="primary" disabled={busy}>{provider ? 'Save' : 'Add provider'}</Button>
                {provider && <Button type="button" tone="danger" disabled={busy || provider.agents > 0} onClick={() => void remove()}>Delete</Button>}
            </div>
        </form>
    );
}
