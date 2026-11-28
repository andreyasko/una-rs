import { For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Specimen, type SpecimenMeta } from '../specimen';

const COLOR_TOKENS = [
    { name: '--bg', role: 'Page canvas' },
    { name: '--surface', role: 'Cards, popups, fields' },
    { name: '--surface-2', role: 'Hover & secondary fills' },
    { name: '--fg', role: 'Primary ink' },
    { name: '--muted', role: 'Secondary ink' },
    { name: '--line', role: 'Subtle divider' },
    { name: '--line-strong', role: 'Control border' },
    { name: '--input-border', role: 'Field edge (≥3:1)' },
    { name: '--accent', role: 'Primary action' },
    { name: '--accent-strong', role: 'Active / hover accent' },
    { name: '--accent-soft', role: 'Selected fill' },
    { name: '--danger', role: 'Destructive action' },
    { name: '--ok', role: 'Success status' },
];

const TYPE_SCALE = [
    { token: '--text-2xl', size: '30 / 26px', sample: 'Display heading' },
    { token: '--text-xl', size: '24 / 20px', sample: 'Page title' },
    { token: '--text-l', size: '18 / 16px', sample: 'Section heading' },
    { token: '--text-m', size: '16 / 14px', sample: 'Body & regular control text' },
    { token: '--text-s', size: '14 / 13px', sample: 'Secondary metadata & small controls' },
    { token: '--text-xs', size: '12 / 12px', sample: 'Chips, timestamps, badges (12px floor)' },
];

function TokensDemo(): JSX.Element {
    return (
        <>
            <Specimen
                id="tokens-colors"
                title="Color Tokens (styles/tokens.css)"
                description="All light and dark surfaces, inks, borders and accents. Toggle Light / Dark in the top bar to verify contrast."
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
                title="Typography & Control Scale"
                description="Type tokens, radii (--radius-s 6px, --radius-m 10px, --radius-l 14px, --radius-full 999px) and control heights."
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
        title: 'Design Tokens (Colors, Surfaces, Typography)',
        description: 'Live CSS custom properties from src/styles/tokens.css across light and dark themes.',
        source: 'styles/tokens.css',
        tags: ['token', 'color', 'surface', 'typography', 'radius', 'dark', 'theme'],
        render: () => <TokensDemo />,
    },
];
