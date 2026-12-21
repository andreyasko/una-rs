/**
 * The account menu as the app draws it: `frame/account-menu.tsx` itself, with the signed-in viewer and the account
 * menu the server answers (`GET /layout/navigation`), standard and compact side by side. Each column measures its
 * open menu against the tokens it should take (docs/web-controls.md, "Sizes come from tokens"), so a size that drifts
 * shows here as well as failing `scripts/controls.mjs`. The agent panel is the same menu through WebMCP.
 */
import { createSignal, For, onSettled, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { navigation } from '../../app/navigation';
import { activeProfile, me } from '../../app/session';
import { AccountMenu } from '../../frame/account-menu';
import { createAgent, type AgentComponent } from '../../ui/agent';
import { Specimen, type SpecimenMeta } from '../specimen';

type Density = 'standard' | 'compact';

/** A part of the menu, the token it takes, and how to read it on the open menu. */
type Part = { part: string; token: string; read: (menu: HTMLElement) => string | null; want?: (box: HTMLElement) => string };

const px = (el: Element | null, prop: 'inline-size' | 'block-size' | 'font-size'): string | null => (el ? getComputedStyle(el).getPropertyValue(prop) : null);
const height = (el: HTMLElement | null): string | null => (el ? `${el.offsetHeight}px` : null);

const PARTS: Part[] = [
    { part: 'Row height', token: '--row-menu-height', read: (m) => height(m.querySelector<HTMLElement>('.ui-menu-item:not(:has(.ui-avatar-sm))')) },
    {
        part: 'Row icon',
        token: '--icon-md (at most --icon-cap)',
        // Beside its label a row's icon is a labelled regular control's: half the height, at most the cap.
        want: (box) => `${Math.min(parseFloat(getComputedStyle(box).getPropertyValue('--icon-md')), parseFloat(getComputedStyle(box).getPropertyValue('--icon-cap')))}px`,
        read: (m) => px(m.querySelector('.u-menu-row-icon > svg'), 'inline-size') },
    { part: 'Row label', token: '--text-s', read: (m) => px(m.querySelector('.ui-menu-item'), 'font-size') },
    { part: 'Profile avatar', token: '--avatar-sm', read: (m) => px(m.querySelector('.ui-menu-profile .ui-avatar-sm'), 'inline-size') },
    { part: 'Chevron', token: '--icon-xs', read: (m) => px(m.querySelector('.ui-menu-switch-icon > svg'), 'inline-size') },
    { part: 'Manage profiles button', token: '--control-sm', read: (m) => height(m.querySelector<HTMLElement>('[data-ui="manage-profiles"]')) },
    { part: 'Its icon', token: '--icon-sm', read: (m) => px(m.querySelector('[data-ui="manage-profiles"] svg'), 'inline-size') },
    { part: 'Footer tools', token: '--control-xs', read: (m) => height(m.querySelector<HTMLElement>('.ui-menu-foot-tools > .button')) },
    { part: 'Their icons', token: '--icon-xs', read: (m) => px(m.querySelector('.ui-menu-foot-tools svg:not(.theme-glyph)'), 'inline-size') },
    { part: 'Width', token: '--menu-width', read: (m) => `${m.offsetWidth}px` },
];

type Row = { part: string; token: string; want: string; got: string | null };

function Column(props: { density: Density; onAction: (density: Density, value: string) => void }): JSX.Element {
    let box: HTMLDivElement | undefined;
    const want = (): Row[] => PARTS.map((p) => ({ part: p.part, token: p.token, want: !box ? '' : p.want ? p.want(box) : getComputedStyle(box).getPropertyValue(p.token).trim(), got: null }));
    const [rows, setRows] = createSignal<Row[]>([]);
    const measure = () => {
        const menu = box?.querySelector<HTMLElement>('.ui-menu-account');
        const open = !!menu?.matches(':popover-open');
        setRows(want().map((r, i) => ({ ...r, got: open && menu ? PARTS[i]!.read(menu) : null })));
    };
    onSettled(() => {
        measure();
        // A popover's `toggle` doesn't bubble; it passes here on its way down.
        const onToggle = () => requestAnimationFrame(measure);
        box?.addEventListener('toggle', onToggle, true);
        return () => box?.removeEventListener('toggle', onToggle, true);
    });
    const label = () => (props.density === 'compact' ? 'Account menu, compact' : 'Account menu, standard');
    return (
        <div class="ui-density-box ui-account-specimen" data-density={props.density} data-ui="account-menu-specimen" ref={(el: HTMLDivElement) => (box = el)}>
            <div class="ui-specimen-row">
                <span class={props.density === 'compact' ? 'chip accent' : 'chip'}>{props.density === 'compact' ? 'Compact · pointer: fine' : 'Standard · touch-safe'}</span>
            </div>
            <Show when={me()} fallback={<p class="ui-compare-note">Sign in to see your own account menu here.</p>}>
                {(m) => (
                    <AccountMenu
                        me={m()}
                        items={navigation()?.account.items ?? []}
                        trigger={<span>{activeProfile()?.display_name ?? 'Account'}</span>}
                        label={label()}
                        triggerClass="button"
                        align="start"
                        onAction={(value) => props.onAction(props.density, value)}
                    />
                )}
            </Show>
            <table class="ui-ref-table ui-account-measure" data-ui="account-menu-measure">
                <thead>
                    <tr>
                        <th scope="col">Part</th>
                        <th scope="col">Token</th>
                        <th scope="col">Takes</th>
                        <th scope="col">Measured</th>
                    </tr>
                </thead>
                <tbody>
                    <For each={rows()}>
                        {(r) => (
                            <tr data-ok={r.got === null ? undefined : String(r.got === r.want)}>
                                <th scope="row">{r.part}</th>
                                <td>
                                    <code>{r.token}</code>
                                </td>
                                <td>{r.want}</td>
                                <td>{r.got === null ? '—' : r.got === r.want ? `${r.got} ✓` : `${r.got} ✗`}</td>
                            </tr>
                        )}
                    </For>
                </tbody>
            </table>
        </div>
    );
}

function AccountMenuSpecimen(): JSX.Element {
    const [said, setSaid] = createSignal('Open either menu: its column measures it against the tokens.');
    const [output, setOutput] = createSignal('');
    const agent = createAgent();
    const ours = (): AgentComponent[] => agent.snapshot().filter((c) => (c.label ?? '').startsWith('Account menu,'));
    const snapshot = () => setOutput(JSON.stringify(ours(), null, 2));
    const openBy = async (density: Density) => {
        const menu = ours().find((c) => c.label === (density === 'compact' ? 'Account menu, compact' : 'Account menu, standard'));
        if (!menu) return setOutput('The menu isn’t on the page (sign in first).');
        const action = menu.actions.find((a) => a === 'open' || a === 'toggle' || a === 'press');
        if (!action) return setOutput(`Its actions: ${menu.actions.join(', ') || 'none'}`);
        const res = await agent.act({ steps: [{ ref: menu.ref, action }] });
        setOutput(JSON.stringify({ act: res, after: ours() }, null, 2));
    };
    return (
        <Specimen
            id="overlays-account-menu"
            title="Account menu: the app’s own, standard and compact"
            description="frame/account-menu.tsx itself, with your account and the account menu the server sends. Each column measures the open menu against its tokens; nothing here is styled for the showcase. Sign out and profile switches are reported, not done."
            source="@ui-sdk/solid/menu"
            tags={['menu', 'account', 'density', 'tokens', 'webmcp']}
            foot={
                <span>
                    Last choice: <strong data-ui="account-menu-said">{said()}</strong>
                </span>
            }
        >
            <div class="ui-account-grid">
                <For each={['standard', 'compact'] as Density[]}>{(d) => <Column density={d} onAction={(density, value) => setSaid(`${value} (${density})`)} />}</For>
            </div>
            <div class="ui-specimen-row">
                <button type="button" class="button small" data-ui="account-agent-snapshot" onClick={snapshot}>
                    agent.snapshot()
                </button>
                <button type="button" class="button small" data-ui="account-agent-open" onClick={() => void openBy('compact')}>
                    agent.act: open the compact menu
                </button>
            </div>
            <Show when={output()}>
                <pre class="ui-mcp-pre" data-ui="account-agent-output">
                    {output()}
                </pre>
            </Show>
        </Specimen>
    );
}

export const ACCOUNT_MENU_SPECIMEN: SpecimenMeta = {
    id: 'overlays-account-menu',
    section: 'overlays',
    title: 'Account menu: the app’s own, standard and compact',
    description: 'The real account menu with live measurements against its tokens, and through WebMCP.',
    source: '@ui-sdk/solid/menu',
    tags: ['menu', 'account', 'density', 'tokens', 'webmcp'],
    render: () => <AccountMenuSpecimen />,
};
