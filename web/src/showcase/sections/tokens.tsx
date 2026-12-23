import { For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Specimen, type SpecimenMeta } from '../specimen';

const COLOR_TOKENS = [
    { name: '--bg', role: 'Page (zinc-100 / #0a0a0c)' },
    { name: '--block', role: 'Blocks and cards, 60% over the page' },
    { name: '--surface', role: 'Menus, popovers, dialogs (opaque)' },
    { name: '--field', role: 'Field fill' },
    { name: '--surface-2', role: 'Muted fill: tracks, disabled fields' },
    { name: '--tint', role: 'Secondary control (ink 8%)' },
    { name: '--tint-hover', role: 'Secondary hovered (12%)' },
    { name: '--row-hover', role: 'Menu or list row hovered' },
    { name: '--row-press', role: 'Menu or list row pressed' },
    { name: '--fg', role: 'Headings and strong words' },
    { name: '--text', role: 'Running text' },
    { name: '--muted', role: 'Meta text' },
    { name: '--label', role: 'Labels, secondary control words' },
    { name: '--line', role: 'Divider' },
    { name: '--control-border', role: 'Control edge: switch, checkbox' },
    { name: '--control-border-soft', role: 'Field ring (80% light, full dark)' },
    { name: '--accent', role: 'Primary fill (step 600)' },
    { name: '--accent-hover', role: 'Primary hovered (700)' },
    { name: '--accent-pressed', role: 'Primary pressed (800)' },
    { name: '--accent-strong', role: 'Links, words of what is on' },
    { name: '--accent-soft', role: 'On / current fill (200 at 60%)' },
    { name: '--accent-current', role: 'Current menu row (100)' },
    { name: '--danger', role: 'Danger words' },
    { name: '--danger-fill', role: 'Danger button' },
    { name: '--ok', role: 'Success' },
    { name: '--focus', role: 'Focus ring' },
];

const TYPE_SCALE = [
    { token: '--text-3xl', size: '36 / 30px · 700', sample: 'Page title' },
    { token: '--text-2xl', size: '30 / 26px', sample: 'Display heading' },
    { token: '--text-xl', size: '24 / 20px', sample: 'Large heading' },
    { token: '--text-title', size: '20 / 18px · 600', sample: 'Block title' },
    { token: '--text-l', size: '18 / 16px', sample: 'Dialog title, xlarge button' },
    { token: '--text-m', size: '16 / 14px', sample: 'Body & regular control text' },
    { token: '--text-s', size: '14 / 13px', sample: 'Labels, secondary metadata & small controls' },
    { token: '--text-xs', size: '12 / 12px', sample: 'Chips, timestamps, badges (12px floor)' },
];

function TokensDemo(): JSX.Element {
    return (
        <>
            <Specimen
                id="tokens-colors"
                title="Color tokens (styles/tokens.css)"
                description="The live colour tokens, light and dark (toggle Dark in the bar). They follow the common defaults in the Colour table above: UNA’s and NEO’s zinc ramp and blue step scale."
                source="styles/tokens.css"
                tags={['tokens', 'colors', 'dark mode']}
            >
                <div class="ui-swatch-grid">
                    <For each={COLOR_TOKENS}>
                        {(tok) => (
                            <div class="ui-swatch">
                                <div class="ui-swatch-color" style={{ background: `var(${tok.name})` }} />
                                <div class="ui-swatch-meta">
                                    <code>{tok.name}</code>
                                    <span>{tok.role}</span>
                                </div>
                            </div>
                        )}
                    </For>
                </div>
            </Specimen>

            <Specimen
                id="tokens-type"
                title="Typography and control scale"
                description="Type tokens (standard / compact) and corners: controls 6 · 10 · 12 · 12 · 14 (--radius-control-*), blocks and cards 20 / 16 compact (--radius-card, --radius-box), menus and popovers 20 / 16 (--radius-popup), menu rows and nested wells 12 / 10 (--radius-row), dialogs 24 / 20 (--radius-dialog), pills 9999. Values and their sources across UNA and NEO are in the tables above."
                source="styles/tokens.css"
                tags={['typography', 'spacing', 'radii']}
            >
                <div class="ui-specimen-stack">
                    <For each={TYPE_SCALE}>
                        {(row) => (
                            <div class="ui-specimen-row">
                                <span class="chip">{row.token} · {row.size}</span>
                                <span style={{ 'font-size': `var(${row.token})` }}>{row.sample}</span>
                            </div>
                        )}
                    </For>
                </div>
            </Specimen>
        </>
    );
}

export const TOKEN_SPECIMENS: SpecimenMeta[] = [
    {
        id: 'tokens-colors',
        section: 'tokens',
        title: 'Design tokens (colors, surfaces, typography)',
        description: 'Live CSS custom properties from src/styles/tokens.css across light and dark themes.',
        source: 'styles/tokens.css',
        tags: ['token', 'color', 'surface', 'typography', 'radius', 'dark', 'theme'],
        render: () => <TokensDemo />,
    },
];
