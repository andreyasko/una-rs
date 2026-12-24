import { createSignal, For, onCleanup, onSettled, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { agentTools, createAgent, hasWebMcp, registerTools, type AgentComponent, type ObservedChange } from '../../ui/agent';
import { ActionBtn, TextField } from '../../ui/field-input';
import { OtpField } from '../../ui/otp-input';
import { Segmented } from '../../ui/segmented';
import { SelectField } from '../../ui/select';
import { SwitchField } from '../../ui/switch';
import { Specimen, type SpecimenMeta } from '../specimen';

const AUDIENCES = [
    { value: 'public', label: 'Everyone (Public)' },
    { value: 'members', label: 'Signed-in members' },
    { value: 'friends', label: 'Friends only' },
    { value: 'private', label: 'Only me (Private)' },
];

const DENSITIES = [
    { value: 'comfortable', label: 'Comfortable' },
    { value: 'compact', label: 'Compact' },
    { value: 'spacious', label: 'Spacious' },
];

function WebMcpComparisonLab(): JSX.Element {
    // Plain semantic HTML state (left column)
    const [natName, setNatName] = createSignal('Maya Chen');
    const [natAudience, setNatAudience] = createSignal('public');
    const [natDigest, setNatDigest] = createSignal(true);
    const [natDensity, setNatDensity] = createSignal('comfortable');
    const [natCode, setNatCode] = createSignal('');
    const [natSaved, setNatSaved] = createSignal('');

    // UI SDK state (right column)
    const [sdkName, setSdkName] = createSignal('Maya Chen');
    const [sdkAudience, setSdkAudience] = createSignal<string | null>('public');
    const [sdkDigest, setSdkDigest] = createSignal(true);
    const [sdkDensity, setSdkDensity] = createSignal('comfortable');
    const [sdkCode, setSdkCode] = createSignal('');
    const [sdkSaved, setSdkSaved] = createSignal('');

    // Agent bridge state
    const [snapshot, setSnapshot] = createSignal<AgentComponent[]>([]);
    const [output, setOutput] = createSignal<string>('Click “Run agent.snapshot()” or “Run 4-step agent.act()” to see what a WebMCP / browser agent reads and executes.');
    const [events, setEvents] = createSignal<ObservedChange[]>([]);
    const [webMcp] = createSignal(hasWebMcp());
    const [allowConfirm, setAllowConfirm] = createSignal(false);

    const agent = createAgent({
        allow: (step) => {
            if (step.confirm) return allowConfirm();
            return true;
        },
    });

    onSettled(() => {
        Object.assign(window, { unaAgent: agent });
        const stopSub = agent.subscribe((change) => {
            setEvents((prev) => [change, ...prev].slice(0, 14));
        });
        const unregister = registerTools(agent, {
            allow: (step) => (step.confirm ? allowConfirm() : true),
        });
        // Capture initial snapshot once components finish mounting.
        queueMicrotask(() => setSnapshot(agent.snapshot()));
        return () => {
            stopSub();
            unregister();
        };
    });

    const refreshSnapshot = () => {
        const snap = agent.snapshot();
        setSnapshot(snap);
        setOutput(JSON.stringify(snap, null, 2));
    };

    const runQuery = async () => {
        const res = await agent.query({ within: 'Default audience' });
        setOutput(JSON.stringify(res, null, 2));
    };

    const runBatchAct = async () => {
        const res = await agent.act({
            steps: [
                { ref: 'Display name', action: 'setValue', args: ['Maya Chen (Agent Edited)'] },
                { ref: 'Default audience', action: 'setValue', args: ['Friends only'] },
                { ref: 'Weekly email digest', action: 'setChecked', args: [!sdkDigest()] },
                { ref: 'Feed density', action: 'setValue', args: [sdkDensity() === 'compact' ? 'spacious' : 'compact'] },
            ],
        });
        setSnapshot(agent.snapshot());
        setOutput(JSON.stringify(res, null, 2));
    };

    const runGuardedPress = async () => {
        const res = await agent.act({
            steps: [{ ref: 'Save settings (UI SDK)', action: 'press' }],
        });
        setSnapshot(agent.snapshot());
        setOutput(JSON.stringify(res, null, 2));
    };

    const showSchemas = () => {
        setOutput(JSON.stringify(agentTools, null, 2));
    };

    return (
        <>
            <Specimen
                id="webmcp-side-by-side"
                title="Side by side: plain semantic HTML vs @ui-sdk/solid with WebMCP"
                description="Both forms below implement the same settings card. Try editing each by hand, then run the Agent / WebMCP Bridge controls underneath to see what an agent discovers and controls."
                source="@ui-sdk/solid/agent"
                tags={['WebMCP', 'comparison', 'live']}
                foot={
                    <>
                        <span>
                            Browser WebMCP (<code>document.modelContext</code>):{' '}
                            <strong>{webMcp() ? 'Available — tools registered' : 'Not exposed in this browser (console: window.unaAgent)'}</strong>
                        </span>
                        <span>Registered UI SDK controls on page: {snapshot().length}</span>
                    </>
                }
            >
                <div class="ui-compare">
                    {/* LEFT: Plain semantic HTML */}
                    <section class="ui-compare-col" aria-label="Plain semantic HTML form">
                        <div class="ui-compare-col-head">
                            <h3>Plain semantic HTML</h3>
                            <span class="chip">controls.css · 0 KB JS</span>
                        </div>
                        <p class="ui-compare-note">
                            Native <code>&lt;input&gt;</code>, <code>&lt;select&gt;</code>, <code>&lt;input type=&quot;checkbox&quot;&gt;</code>,{' '}
                            <code>&lt;button&gt;</code>. Fast SSR, zero JS overhead — browser agents must scrape the DOM/a11y tree and click/type step-by-step.
                        </p>

                        <div class="ui-field-col">
                            <label for="nat-name">Display name (native)</label>
                            <input
                                id="nat-name"
                                class="ui-input"
                                type="text"
                                value={natName()}
                                onInput={(e) => setNatName(e.currentTarget.value)}
                            />
                        </div>

                        <div class="ui-field-col">
                            <label for="nat-audience">Default audience (native)</label>
                            <select
                                id="nat-audience"
                                class="ui-input"
                                value={natAudience()}
                                onChange={(e) => setNatAudience(e.currentTarget.value)}
                            >
                                <For each={AUDIENCES}>{(a) => <option value={a.value}>{a.label}</option>}</For>
                            </select>
                        </div>

                        <label class="ui-check-row">
                            <input
                                type="checkbox"
                                checked={natDigest()}
                                onChange={(e) => setNatDigest(e.currentTarget.checked)}
                            />
                            <span>Weekly email digest (native)</span>
                        </label>

                        <div class="ui-field-col">
                            <span class="ui-field-label" id="nat-density">Feed density (native chips)</span>
                            <div class="ui-specimen-row" role="group" aria-labelledby="nat-density">
                                <For each={DENSITIES}>
                                    {(d) => (
                                        <button
                                            type="button"
                                            class="button chip"
                                            aria-pressed={natDensity() === d.value ? 'true' : 'false'}
                                            onClick={() => setNatDensity(d.value)}
                                        >
                                            {d.label}
                                        </button>
                                    )}
                                </For>
                            </div>
                        </div>

                        <div class="ui-field-col">
                            <label for="nat-otp">2FA code (native input)</label>
                            <input
                                id="nat-otp"
                                class="ui-input"
                                type="text"
                                inputmode="numeric"
                                autocomplete="one-time-code"
                                maxlength={6}
                                placeholder="123456"
                                value={natCode()}
                                onInput={(e) => setNatCode(e.currentTarget.value)}
                            />
                        </div>

                        <div class="ui-specimen-row">
                            <button
                                type="button"
                                class="button primary"
                                onClick={() => setNatSaved(`Saved: ${natName()} / ${natAudience()} / ${natDensity()}`)}
                            >
                                Save settings (native)
                            </button>
                            <Show when={natSaved()}>{(s) => <span class="ui-compare-note">{s()}</span>}</Show>
                        </div>
                    </section>

                    {/* RIGHT: @ui-sdk/solid */}
                    <section class="ui-compare-col" aria-label="UI SDK form">
                        <div class="ui-compare-col-head">
                            <h3>@ui-sdk/solid with WebMCP</h3>
                            <span class="chip accent">agent bridge</span>
                        </div>
                        <p class="ui-compare-note">
                            Auto-registered with <code>createAgent()</code> &amp; <code>registerTools()</code>. Agents read state with{' '}
                            <code>snapshot</code>, inspect closed choices with <code>query</code>, and batch edits via <code>act</code> with{' '}
                            <code>source: &quot;agent&quot;</code>, <code>data-agent-confirm</code>, and automatic <code>[redacted]</code> on OTP/secrets.
                        </p>

                        <TextField
                            label="Display name"
                            value={sdkName()}
                            onValueChange={(v) => setSdkName(v)}
                        />

                        <SelectField
                            label="Default audience"
                            options={AUDIENCES}
                            value={sdkAudience()}
                            onValueChange={(v) => setSdkAudience(v)}
                        />

                        <SwitchField
                            label="Weekly email digest"
                            description="Send one summary email every Monday morning."
                            checked={sdkDigest()}
                            onCheckedChange={(v) => setSdkDigest(v)}
                        />

                        <div class="ui-field-col">
                            <span class="ui-field-label">Feed density</span>
                            <Segmented
                                label="Feed density"
                                options={DENSITIES}
                                value={sdkDensity()}
                                onValueChange={(v) => setSdkDensity(v)}
                            />
                        </div>

                        <OtpField
                            label="2FA verification code"
                            description="Auto-redacted as [redacted] in agent snapshots and change logs."
                            value={sdkCode()}
                            onValueChange={(v) => setSdkCode(v)}
                        />

                        <div class="ui-specimen-row">
                            <ActionBtn
                                variant="primary"
                                confirm="Apply profile & notification settings for Maya Chen"
                                onPress={(src) =>
                                    setSdkSaved(`Saved (${src}): ${sdkName()} / ${sdkAudience()} / ${sdkDensity()}`)
                                }
                            >
                                Save settings (UI SDK)
                            </ActionBtn>
                            <Show when={sdkSaved()}>{(s) => <span class="ui-compare-note">{s()}</span>}</Show>
                        </div>
                    </section>
                </div>

                {/* Live Agent / WebMCP Simulator */}
                <div class="ui-specimen-row">
                    <button type="button" class="button small primary" onClick={refreshSnapshot}>
                        Run agent.snapshot()
                    </button>
                    <button type="button" class="button small" onClick={() => void runQuery()}>
                        Run agent.query(&quot;Default audience&quot;)
                    </button>
                    <button type="button" class="button small" onClick={() => void runBatchAct()}>
                        Run 4-step agent.act()
                    </button>
                    <button type="button" class="button small" onClick={() => void runGuardedPress()}>
                        Test data-agent-confirm ({allowConfirm() ? 'allowed' : 'blocked'})
                    </button>
                    <button
                        type="button"
                        class="button chip"
                        aria-pressed={allowConfirm() ? 'true' : 'false'}
                        onClick={() => setAllowConfirm((v) => !v)}
                    >
                        Allow confirmed presses
                    </button>
                    <button type="button" class="button ghost small" onClick={showSchemas}>
                        View WebMCP tool schemas
                    </button>
                </div>

                <div class="ui-mcp-grid">
                    <div class="ui-mcp-panel">
                        <h3>Bridge output (snapshot, query, act, schemas)</h3>
                        <pre class="ui-mcp-pre">{output()}</pre>
                    </div>
                    <div class="ui-mcp-panel">
                        <h3>Live agent.subscribe() stream (mouse, keyboard, agent)</h3>
                        <Show
                            when={events().length > 0}
                            fallback={
                                <p class="ui-compare-note">
                                    Interact with any UI SDK control on the right (or click &ldquo;Run 4-step agent.act()&rdquo;). Notice plain HTML edits on the left emit nothing here, while OTP values are automatically <code>[redacted]</code>.
                                </p>
                            }
                        >
                            <ul class="ui-mcp-log">
                                <For each={events()}>
                                    {(ev) => (
                                        <li>
                                            <span>
                                                <strong>{ev.label ?? ev.component}</strong> · <code>{ev.key}</code>:{' '}
                                                <code>{JSON.stringify(ev.previous)}</code> → <code>{JSON.stringify(ev.value)}</code>
                                            </span>
                                            <span class={ev.source === 'agent' ? 'chip accent' : 'chip'}>
                                                {ev.source} ({ev.reason})
                                            </span>
                                        </li>
                                    )}
                                </For>
                            </ul>
                        </Show>
                    </div>
                </div>
            </Specimen>

            <Specimen
                id="webmcp-tradeoffs"
                title="Architectural trade-offs: semantic HTML vs @ui-sdk/solid"
                description="Use this matrix when deciding whether a screen control should stay plain HTML + controls.css or move behind a lazy @ui-sdk/solid wrapper."
                source="decision matrix"
                tags={['budget', 'a11y', 'WebMCP']}
            >
                <div class="ui-grid-scroll">
                    <div class="ui-matrix-scroll">
                        <table class="ui-matrix">
                            <thead>
                                <tr>
                                    <th>Dimension</th>
                                    <th>Plain Semantic HTML + controls.css</th>
                                    <th>@ui-sdk/solid (behind web/src/ui/)</th>
                                </tr>
                            </thead>
                            <tbody>
                                <tr>
                                    <td><strong>First-load JS budget</strong></td>
                                    <td><strong>0 KB</strong> — safe on guest SSR and within the first-load and takeover budgets (<code>npm run budget</code>).</td>
                                    <td>Shared popup/core chunks are ~24–35 KB gz; <strong>must stay lazy</strong> (route or hover/focus intent).</td>
                                </tr>
                                <tr>
                                    <td><strong>Agent / WebMCP</strong></td>
                                    <td>Invisible to <code>createAgent()</code>; browser agents click/type through the DOM accessibility tree (more turns &amp; tokens).</td>
                                    <td>First-class <code>snapshot</code>, <code>query</code> (even closed lists), batched <code>act</code>, <code>source: &quot;agent&quot;</code>, <code>data-agent-confirm</code>, auto-redacted secrets.</td>
                                </tr>
                                <tr>
                                    <td><strong>Complex interactions</strong></td>
                                    <td>Limited: no top-layer popups with flip/shift, no async combobox, no command palette, no swipe sheets.</td>
                                    <td>Top-layer popovers, inert/focus trap, RTL arrow nav, mobile sheet presentation, paste-ready OTP slots.</td>
                                </tr>
                                <tr>
                                    <td><strong>Simplicity &amp; stability</strong></td>
                                    <td>Zero dependency churn; works identically in every browser and screen reader forever.</td>
                                    <td>Currently <code>0.1.0-beta.13</code>; requires wrapper boundary in <code>src/ui/</code> and catalog i18n wiring.</td>
                                </tr>
                                <tr>
                                    <td><strong>Sweet spot in una-rs</strong></td>
                                    <td>Feed cards, links, primary/ghost buttons, plain text/textarea fields, guest SSR pages.</td>
                                    <td>Dialogs, sheets, menus, popovers, command palette, comboboxes, tabs, toasts, OTP/2FA, selects, switches, segmented filters, Studio forms.</td>
                                </tr>
                            </tbody>
                        </table>
                    </div>
                </div>
            </Specimen>
        </>
    );
}

export const WEBMCP_SPECIMENS: SpecimenMeta[] = [
    {
        id: 'webmcp-side-by-side',
        section: 'webmcp',
        title: 'Side by side: plain semantic HTML vs @ui-sdk/solid with WebMCP',
        description: 'Live comparison of native HTML controls against UI SDK components with interactive snapshot, query, batch act, confirm gates, and secret redaction.',
        source: '@ui-sdk/solid/agent',
        tags: ['webmcp', 'agent', 'snapshot', 'act', 'query', 'compare', 'select', 'switch', 'otp', 'segmented'],
        render: () => <WebMcpComparisonLab />,
    },
];
