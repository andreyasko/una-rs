import { createSignal, For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Specimen, type SpecimenMeta } from '../specimen';
import { SPEC_CHECK_SPECIMEN } from './spec-check';

const PlusIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
        <path d="M12 5v14M5 12h14" />
    </svg>
);

const SearchIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
        <path d="m21 21-4.3-4.3M4 11a7 7 0 1 0 14 0 7 7 0 1 0-14 0" />
    </svg>
);

/**
 * Sketch 1: 44 px touch anchor, UNA's and NEO's five steps, and UNA's
 * compact steps for fine pointers.
 */
function ScaleLadderSketch(): JSX.Element {
    const std = [
        { name: 'mini', px: 28, tw: 'h-7', x: 70, accent: false },
        { name: 'small', px: 36, tw: 'h-9', x: 205, accent: false },
        { name: 'regular', px: 44, tw: 'h-11', x: 345, accent: true },
        { name: 'large', px: 52, tw: 'h-13', x: 490, accent: false },
        { name: 'xlarge', px: 60, tw: 'h-15', x: 635, accent: false },
    ];
    const cmp = [
        { name: 'mini', px: 24, tw: 'h-6', x: 70 },
        { name: 'small', px: 32, tw: 'h-8', x: 205 },
        { name: 'regular', px: 40, tw: 'h-10', x: 345 },
        { name: 'large', px: 48, tw: 'h-12', x: 490 },
        { name: 'xlarge', px: 56, tw: 'h-14', x: 635 },
    ];
    const barW = 104;
    const stdBaseY = 104;
    const cmpBaseY = 236;

    return (
        <figure class="ui-sketch-card">
            <div class="ui-sketch-scroll" dir="ltr" tabindex="0" role="region" aria-label="Control scale diagram">
                <svg viewBox="0 0 800 282" class="ui-sketch-svg" role="img" aria-label="Control scale diagram comparing Standard 28 to 60 px heights with Compact 24 to 56 px heights">
                    <defs>
                        <marker id="sk-arrow" viewBox="0 0 8 8" refX="4" refY="4" markerWidth="6" markerHeight="6" orient="auto-start-reverse">
                            <path d="M1 1.5 L6.5 4 L1 6.5" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" />
                        </marker>
                    </defs>

                    {/* Row captions */}
                    <text x="16" y="24" class="sk-kicker">STANDARD · TOUCH-FIRST (4 px GRID · 44 px ANCHOR)</text>
                    <text x="16" y="160" class="sk-kicker sk-accent">COMPACT · @media (pointer: fine) (UNA’S COMPACT STEPS)</text>

                    {/* Baseline guides */}
                    <line x1="48" y1={stdBaseY} x2="764" y2={stdBaseY} class="sk-guide" />
                    <line x1="48" y1={cmpBaseY} x2="764" y2={cmpBaseY} class="sk-guide" />

                    {/* Standard bars */}
                    <For each={std}>
                        {(b) => {
                            const y = stdBaseY - b.px;
                            return (
                                <g>
                                    <rect
                                        x={b.x}
                                        y={y}
                                        width={barW}
                                        height={b.px}
                                        rx={b.px / 4}
                                        class={b.accent ? 'sk-box-accent' : 'sk-box'}
                                    />
                                    {/* Sketch corner ticks */}
                                    <line x1={b.x - 10} y1={y} x2={b.x - 3} y2={y} class="sk-tick" />
                                    <line x1={b.x - 10} y1={stdBaseY} x2={b.x - 3} y2={stdBaseY} class="sk-tick" />
                                    <line x1={b.x - 7} y1={y + 2} x2={b.x - 7} y2={stdBaseY - 2} class="sk-dim" />
                                    <text x={b.x + barW / 2} y={y + b.px / 2 + 4} text-anchor="middle" class={b.accent ? 'sk-label-accent' : 'sk-label'}>
                                        {b.px}px
                                    </text>
                                    <text x={b.x + barW / 2} y={stdBaseY + 16} text-anchor="middle" class="sk-sub">
                                        {b.name} · {b.tw}
                                    </text>
                                </g>
                            );
                        }}
                    </For>

                    {/* +8 cadence arcs */}
                    <path d="M 122 66 Q 186 42 252 60" class="sk-arc" />
                    <text x="188" y="45" text-anchor="middle" class="sk-note">+8</text>
                    <path d="M 258 58 Q 324 34 392 52" class="sk-arc" />
                    <text x="326" y="38" text-anchor="middle" class="sk-note">+8</text>
                    <path d="M 398 50 Q 466 26 534 44" class="sk-arc" />
                    <text x="467" y="30" text-anchor="middle" class="sk-note">+8</text>
                    <path d="M 544 42 Q 612 18 680 36" class="sk-arc" />
                    <text x="612" y="22" text-anchor="middle" class="sk-note">+8</text>

                    {/* 44px anchor annotation */}
                    <text x="397" y="20" text-anchor="middle" class="sk-badge-text">Apple HIG 44 pt</text>
                    <path d="M 397 25 L 397 56" class="sk-pointer" marker-end="url(#sk-arrow)" />

                    {/* Vertical shift connectors */}
                    <For each={cmp}>
                        {(b, i) => {
                            const y = cmpBaseY - b.px;
                            const delta = std[i()].px - b.px;
                            return (
                                <g>
                                    <line x1={b.x + barW / 2} y1={stdBaseY + 22} x2={b.x + barW / 2} y2={y - 6} class="sk-drop" marker-end="url(#sk-arrow)" />
                                    <text x={b.x + barW / 2 + 8} y={stdBaseY + 37} class="sk-note">−{delta}</text>
                                    <rect
                                        x={b.x}
                                        y={y}
                                        width={barW}
                                        height={b.px}
                                        rx={b.px / 4}
                                        class={b.name === 'regular' ? 'sk-box-accent-soft' : 'sk-box-dash'}
                                    />
                                    <text x={b.x + barW / 2} y={y + b.px / 2 + 4} text-anchor="middle" class={b.name === 'regular' ? 'sk-label-accent' : 'sk-label'}>
                                        {b.px}px
                                    </text>
                                    <text x={b.x + barW / 2} y={cmpBaseY + 16} text-anchor="middle" class="sk-sub">
                                        {b.name} · {b.tw}
                                    </text>
                                </g>
                            );
                        }}
                    </For>

                    {/* WCAG 24px note */}
                    <text x="122" y="272" text-anchor="middle" class="sk-ok">WCAG 2.2 AA ≥ 24 px ✓</text>
                    <text x="397" y="272" text-anchor="middle" class="sk-note">UNA’s html[data-density="compact"]</text>
                    <text x="687" y="272" text-anchor="middle" class="sk-note">100% stock Tailwind</text>
                </svg>
            </div>
            <figcaption>
                <strong>Sketch 1 — The 44 px anchor and a +8 ladder.</strong> Standard is five steps of 8 around <code>44 px</code>: <code>28 / 36 / 44 / 52 / 60</code>, each with corners a quarter of its height and an icon of <code>16 / 20 / 24 / 28 / 32</code>.
                Compact, under <code>@media (pointer: fine)</code> only, is the same ladder 4 px down: <code>24 / 32 / 40 / 48 / 56</code>, with the same icons in less padding.
            </figcaption>
        </figure>
    );
}

/**
 * Sketch 2: Touch target geometry — why 28px + 8px hit slop passes 44px,
 * why 24px fails on touch (40px < 44px, or overlaps neighbours at ±10px),
 * and why 24px works cleanly with pointer: fine.
 */
function TouchTargetSketch(): JSX.Element {
    return (
        <figure class="ui-sketch-card">
            <div class="ui-sketch-scroll" dir="ltr" tabindex="0" role="region" aria-label="Touch target diagram">
                <svg viewBox="0 0 800 248" class="ui-sketch-svg" role="img" aria-label="Touch target geometry comparing 28px mini button with 44px hit area against 24px button failing touch target and passing mouse target">
                    {/* Panel A: 28px mini passes */}
                    <g transform="translate(16, 12)">
                        <rect x="0" y="0" width="244" height="222" rx="12" class="sk-panel" />
                        <text x="14" y="24" class="sk-kicker">A · STANDARD MINI (28 px)</text>
                        <text x="14" y="40" class="sk-ok">28 + 8 + 8 = 44 px ✓</text>

                        {/* 44px ::after hit area */}
                        <rect x="52" y="76" width="124" height="68" rx="10" class="sk-hit-ok" />
                        {/* 28px visible button */}
                        <rect x="52" y="90" width="124" height="40" rx="7" class="sk-box-accent" />
                        <text x="114" y="114" text-anchor="middle" class="sk-label-accent">28 px button</text>

                        {/* Sketched fingertip circle (44px) */}
                        <circle cx="114" cy="110" r="33" class="sk-finger" />

                        {/* Dimension brackets */}
                        <line x1="188" y1="76" x2="188" y2="144" class="sk-dim-ok" />
                        <line x1="183" y1="76" x2="193" y2="76" class="sk-dim-ok" />
                        <line x1="183" y1="144" x2="193" y2="144" class="sk-dim-ok" />
                        <text x="198" y="114" class="sk-ok">44</text>

                        <text x="14" y="176" class="sk-note">::after expands ±8 px vertically</text>
                        <text x="14" y="192" class="sk-note">(all sides on icon-only mini).</text>
                        <text x="14" y="208" class="sk-note">Layout box stays compact (28 px).</text>
                    </g>

                    {/* Panel B: 24px on touch fails */}
                    <g transform="translate(278, 12)">
                        <rect x="0" y="0" width="244" height="222" rx="12" class="sk-panel" />
                        <text x="14" y="24" class="sk-kicker">B · 24 px ON TOUCH</text>
                        <text x="14" y="40" class="sk-danger">24 + 8 + 8 = 40 &lt; 44 px ✗</text>

                        {/* Adjacent 24px buttons with 8px gap showing ±10px overlap */}
                        <rect x="26" y="74" width="84" height="68" rx="9" class="sk-hit-bad" />
                        <rect x="128" y="74" width="84" height="68" rx="9" class="sk-hit-bad" />
                        {/* Overlap hatch */}
                        <rect x="110" y="74" width="18" height="68" class="sk-overlap" />

                        <rect x="38" y="92" width="60" height="32" rx="6" class="sk-box" />
                        <text x="68" y="112" text-anchor="middle" class="sk-label">24 px</text>
                        <rect x="140" y="92" width="60" height="32" rx="6" class="sk-box" />
                        <text x="170" y="112" text-anchor="middle" class="sk-label">24 px</text>

                        <text x="119" y="66" text-anchor="middle" class="sk-danger">overlap!</text>
                        <line x1="119" y1="70" x2="119" y2="146" class="sk-dim-bad" />

                        <text x="14" y="176" class="sk-note">±8 px slop still misses 44 px.</text>
                        <text x="14" y="192" class="sk-note">±10 px slop collides across 8 px</text>
                        <text x="14" y="208" class="sk-note">gaps in toolbars and action rows.</text>
                    </g>

                    {/* Panel C: 24px with pointer: fine passes */}
                    <g transform="translate(540, 12)">
                        <rect x="0" y="0" width="244" height="222" rx="12" class="sk-panel" />
                        <text x="14" y="24" class="sk-kicker">C · COMPACT (POINTER: FINE)</text>
                        <text x="14" y="40" class="sk-ok">24 × 24 px · WCAG 2.5.8 ✓</text>

                        <rect x="52" y="92" width="118" height="34" rx="6" class="sk-box-accent-soft" />
                        <text x="111" y="113" text-anchor="middle" class="sk-label-accent">24 px button</text>

                        {/* Sketched mouse pointer */}
                        <path d="M 156 116 L 156 142 L 163 135 L 169 146 L 173 144 L 167 133 L 176 133 Z" class="sk-cursor" />

                        <text x="14" y="176" class="sk-note">Scoped inside @media (pointer: fine)</text>
                        <text x="14" y="192" class="sk-note">so coarse touch devices ignore</text>
                        <text x="14" y="208" class="sk-note">compact mode automatically.</text>
                    </g>
                </svg>
            </div>
            <figcaption>
                <strong>Sketch 2 — Touch envelope geometry.</strong> Why Standard stays at <code>28 / 36 / 44</code> across touch and default desktop, while <code>24 / 32 / 40</code> is strictly gated behind <code>@media (pointer: fine)</code>.
            </figcaption>
        </figure>
    );
}

/**
 * Sketch 3: Row-lock alignment (20/28/36/44 avatars locked to buttons)
 * plus the 64px bridge plugging the 44→96 gap into the display tier (64/96/160/320).
 */
function AvatarBridgeSketch(): JSX.Element {
    const rowSteps = [
        { token: '2xs', std: 20, cmp: 16, r: 10, x: 46, btn: null },
        { token: 'xs', std: 28, cmp: 24, r: 14, x: 112, btn: 'mini' },
        { token: 'sm', std: 36, cmp: 32, r: 18, x: 186, btn: 'small' },
        { token: 'md', std: 44, cmp: 40, r: 22, x: 268, btn: 'regular' },
    ];
    const displaySteps = [
        { token: 'lg', std: 64, cmp: 56, r: 26, x: 396, tw: 'size-16', note: '64 px bridge', highlight: true },
        { token: 'xl', std: 96, cmp: 80, r: 34, x: 492, tw: 'size-24', note: 'UNA ava · NEO 2xl', highlight: false },
        { token: '2xl', std: 160, cmp: 128, r: 44, x: 602, tw: 'size-40', note: 'NEO 3xl (½ of 320)', highlight: false },
        { token: '3xl', std: 320, cmp: 256, r: 56, x: 726, tw: 'size-80', note: 'NEO 4xl (2× 160)', highlight: false },
    ];
    const centerY = 128;

    return (
        <figure class="ui-sketch-card">
            <div class="ui-sketch-scroll" dir="ltr" tabindex="0" role="region" aria-label="Avatar scale diagram">
                <svg viewBox="0 0 800 274" class="ui-sketch-svg" role="img" aria-label="Unified 8-step avatar scale showing row tier 20 to 44 px aligned to buttons, the 64 px geometric bridge, and display tier 64 to 320 px">
                    {/* Zone dividers */}
                    <rect x="14" y="14" width="306" height="246" rx="12" class="sk-panel" />
                    <text x="26" y="34" class="sk-kicker">ROW TIER · LINEAR +8 px (LOCKS TO CONTROLS)</text>

                    <rect x="334" y="14" width="452" height="246" rx="12" class="sk-panel" />
                    <text x="346" y="34" class="sk-kicker sk-accent">DISPLAY TIER · 2 / 3 / 5 / 10 × 32 px (GEOMETRIC)</text>

                    {/* Horizontal center line */}
                    <line x1="26" y1={centerY} x2="774" y2={centerY} class="sk-guide" />

                    {/* Row avatars + matched button silhouettes */}
                    <For each={rowSteps}>
                        {(a) => (
                            <g>
                                <circle cx={a.x} cy={centerY} r={a.r} class={a.token === 'md' ? 'sk-box-accent' : 'sk-box'} />
                                <text x={a.x} y={centerY + 4} text-anchor="middle" class={a.token === 'md' ? 'sk-label-accent' : 'sk-label'}>
                                    {a.std}
                                </text>
                                <text x={a.x} y={centerY + a.r + 18} text-anchor="middle" class="sk-sub">
                                    {a.token} ({a.cmp})
                                </text>
                                {a.btn && (
                                    <g>
                                        <rect x={a.x - 18} y={centerY - a.r - 36} width="36" height={Math.max(16, a.r)} rx="5" class="sk-box-dash" />
                                        <text x={a.x} y={centerY - a.r - 42} text-anchor="middle" class="sk-note">
                                            {a.btn}
                                        </text>
                                    </g>
                                )}
                            </g>
                        )}
                    </For>

                    {/* Geometric bridge callout */}
                    <path d="M 294 108 Q 344 58 374 102" class="sk-arc-accent" />
                    <text x="342" y="64" text-anchor="middle" class="sk-badge-text">√(44×96) ≈ 64</text>

                    {/* Display avatars (proportionally scaled to fit diagram) */}
                    <For each={displaySteps}>
                        {(d) => (
                            <g>
                                <circle cx={d.x} cy={centerY} r={d.r} class={d.highlight ? 'sk-box-accent' : 'sk-box'} />
                                {/* Inner dashed ring showing compact proportion */}
                                <circle cx={d.x} cy={centerY} r={d.r * (d.cmp / d.std)} class="sk-inner-ring" />
                                <text x={d.x} y={centerY + 4} text-anchor="middle" class={d.highlight ? 'sk-label-accent' : 'sk-label'}>
                                    {d.std}
                                </text>
                                <text x={d.x} y={centerY + d.r + 16} text-anchor="middle" class="sk-sub">
                                    {d.token} · {d.cmp} cmp
                                </text>
                                <text x={d.x} y={centerY + d.r + 30} text-anchor="middle" class="sk-note">
                                    {d.tw}
                                </text>
                                <text x={d.x} y={centerY - d.r - 10} text-anchor="middle" class="sk-note">
                                    {d.note}
                                </text>
                            </g>
                        )}
                    </For>

                    {/* Retina variant bracket */}
                    <line x1="26" y1="242" x2="306" y2="242" class="sk-dim" />
                    <text x="166" y="254" text-anchor="middle" class="sk-note">@2x variant: 96 px (thumb)</text>
                    <line x1="358" y1="242" x2="532" y2="242" class="sk-dim" />
                    <text x="445" y="254" text-anchor="middle" class="sk-note">@2x: 192 px</text>
                    <line x1="556" y1="242" x2="774" y2="242" class="sk-dim" />
                    <text x="665" y="254" text-anchor="middle" class="sk-note">@2x: 320 / 640 px</text>
                </svg>
            </div>
            <figcaption>
                <strong>Sketch 3 — Row lock &amp; the 64 px bridge.</strong> Row avatars (<code>20 / 28 / 36 / 44</code>) align pixel-for-pixel with buttons and inputs.
                Inserting <code>64 px</code> (<code>56 px</code> compact) bridges the 2.18× jump to <code>96 px</code> at its geometric midpoint and gives 100% built-in Tailwind classes across all 8 steps in both modes.
            </figcaption>
        </figure>
    );
}

const SCALE_MATRIX = [
    { group: 'Controls', token: '--control-xs (mini)', std: '28 px · h-7', cmp: '24 px · h-6', notes: '+8 px ::after hit → 44 px on touch; WCAG 2.5.8 24 px min on mouse' },
    { group: 'Controls', token: '--control-sm (small)', std: '36 px · h-9', cmp: '32 px · h-8', notes: '+4 px ::after hit → 44 px on touch; chips, toolbars, search' },
    { group: 'Controls', token: '--control-md (regular)', std: '44 px · h-11', cmp: '40 px · h-10', notes: 'Default button & input; native Apple HIG 44 pt tap target' },
    { group: 'Controls', token: '--control-lg (large)', std: '52 px · h-13', cmp: '48 px · h-12', notes: 'Primary form CTAs, prominent auth actions' },
    { group: 'Controls', token: '--control-xl (xlarge)', std: '60 px · h-15', cmp: '56 px · h-14', notes: 'Hero CTAs (UNA’s and NEO’s are 64, compact 52)' },
    { group: 'Avatars', token: '--avatar-2xs / xs / sm / md', std: '20 / 28 / 36 / 44 px', cmp: '16 / 24 / 32 / 40 px', notes: 'Row tier · size-5/7/9/11 (std) · size-4/6/8/10 (cmp)' },
    { group: 'Avatars', token: '--avatar-lg / xl / 2xl / 3xl', std: '64 / 96 / 160 / 320 px', cmp: '56 / 80 / 128 / 256 px', notes: 'Display tier · size-16/24/40/80 (std) · size-14/20/32/64 (cmp)' },
    { group: 'Avatars', token: '--avatar-rail', std: '32 px', cmp: '28 px', notes: 'The account at the sidebar’s foot, inside its row' },
    { group: 'Icons', token: '--icon-xs .. --icon-xl', std: '16 / 20 / 24 / 28 / 32 px', cmp: '16 / 20 / 24 / 28 / 32 px', notes: 'By the control’s size, the same in compact: never under 16, so compact takes its room from padding and corners. Corners a quarter of the height: 7 / 9 / 11 / 13 / 15 (compact 6 / 8 / 10 / 12 / 14); the spec check above' },
    { group: 'Typography', token: '--text-xs .. --text-2xl', std: '12 / 14 / 16 / 18 / 24 / 30', cmp: '12 / 13 / 15 / 17 / 22 / 28', notes: '16 px standard stops iOS input zoom; 12 px floor keeps Cyrillic sharp' },
    { group: 'Spacing', token: '--space-1 .. --space-7', std: '4 / 8 / 12 / 16 / 24 / 32 / 48', cmp: '4 / 6 / 10 / 12 / 16 / 24 / 36', notes: 'All even integers; bar 56 → 48 px, card pad 20 → 16 px' },
];

function SampleDensityCard(props: { mode: 'standard' | 'compact'; title: string; badge: string }): JSX.Element {
    return (
        <div class="ui-density-box" data-density={props.mode}>
            <div class="ui-compare-col-head">
                <h3>{props.title}</h3>
                <span class={props.mode === 'compact' ? 'chip accent' : 'chip'}>{props.badge}</span>
            </div>
            <div class="card ui-density-sample">
                <div class="who-line">
                    <span class="face" aria-hidden="true">M</span>
                    <div class="who-words">
                        <span class="author">Maya Chen</span>
                        <span class="meta">2h ago · Product Design</span>
                    </div>
                </div>
                <p class="ui-density-copy">
                    Standard anchors at 44 px with 16 px body text so touch targets and iOS inputs feel effortless.
                    Compact takes UNA’s compact control steps and scales text to 15/16 (body 15 px, small 13, large 17) on desktop pointers only.
                </p>
                <div class="ui-density-form">
                    <input class="ui-input" type="text" value="Write a quick reply…" aria-label={`Sample input (${props.mode})`} />
                    <button type="button" class="button primary">Reply</button>
                </div>
                <div class="ui-specimen-row">
                    <button type="button" class="button mini">Mini</button>
                    <button type="button" class="button small">Small</button>
                    <button type="button" class="button">Regular</button>
                    <button type="button" class="button ghost icon small" aria-label={`Search (${props.mode})`}>
                        <SearchIcon />
                    </button>
                </div>
            </div>
        </div>
    );
}

function SizingOverviewDemo(): JSX.Element {
    const [showHits, setShowHits] = createSignal(true);

    return (
        <>
            <Specimen
                id="sizing-rationale"
                title="Unified cross-platform scale (UNA PHP · una-rs · NEO)"
                description="una-rs’s geometry for buttons, inputs, avatars, typography and spacing: touch-safe 44 px Standard everywhere, plus UNA’s Compact mode strictly for desktop fine pointers. The control steps are a +8 ladder (28/36/44/52/60, compact 24/32/40/48/56): UNA’s and NEO’s up to large, but compact regular and large 4 px over UNA’s and xlarge 60 rather than 64 (the tables above)."
                source="tokens.css + controls.css"
                tags={['scale', 'una-php', 'neo', 'density', 'wcag']}
                foot={<code>Standard: 28/36/44/52/60 · Compact (pointer: fine): 24/32/40/48/56</code>}
            >
                <ScaleLadderSketch />
                <div class="ui-rationale-grid">
                    <div class="ui-rationale-card">
                        <h3>Why 44 px for standard?</h3>
                        <p>
                            Matches Apple HIG 44 pt and UNA PHP Artificer / NEO&rsquo;s existing <code>min-h-11</code> rhythm.
                            Regular, large and xlarge controls need zero hit slop, and <code>16 px</code> input text prevents iOS Safari from auto-zooming on focus.
                        </p>
                    </div>
                    <div class="ui-rationale-card">
                        <h3>Why 4 px down for compact?</h3>
                        <p>
                            Every step gives up <code>4 px</code>, so compact is the same ladder on the 8 px grid (<code>24 / 32 / 40 / 48 / 56</code>) and a control keeps its rank:
                            regular stays the 40 px desktop target. Touch screens never get it.
                        </p>
                    </div>
                    <div class="ui-rationale-card">
                        <h3>Why a 12 px text floor and even gaps?</h3>
                        <p>
                            Holding <code>--text-xs</code> at <code>12 px</code> even in Compact protects WCAG legibility and keeps Cyrillic glyphs
                            (<code>ж, ш, щ, ы</code>) sharp on 1× displays. Keeping every compact gap even (<code>4/6/10/12/16/24/36</code>) avoids half-pixel jitter.
                        </p>
                    </div>
                </div>
            </Specimen>

            <Specimen
                id="sizing-touch"
                title="Touch target geometry and live hit-area inspector"
                description="Why 24 px fails touch accessibility even with 8 px hit slop (40 < 44 px), and how Standard mini (28 px) and small (36 px) reach 44 px invisibly via ::after."
                source="controls.css"
                tags={['touch', 'wcag-2.5.5', 'wcag-2.5.8', 'hit-slop']}
                foot={<code>--hit-xs: 8px (28+16=44) · --hit-sm: 4px (36+8=44) · 0px in compact</code>}
            >
                <TouchTargetSketch />

                <div class="ui-specimen-row">
                    <button
                        type="button"
                        class="button chip"
                        aria-pressed={showHits() ? 'true' : 'false'}
                        onClick={() => setShowHits((v) => !v)}
                    >
                        {showHits() ? 'Hide 44 px ::after hit envelopes' : 'Show 44 px ::after hit envelopes'}
                    </button>
                    <span class="ui-compare-note">
                        Toggle <strong>Density</strong> in the sticky bar above to watch the dashed hit envelopes appear in Standard and collapse in Compact.
                    </span>
                </div>

                <div class={showHits() ? 'ui-hit-stage ui-hit-debug' : 'ui-hit-stage'}>
                    <div class="ui-specimen-row">
                        <button type="button" class="button mini">Mini</button>
                        <button type="button" class="button small">Small</button>
                        <button type="button" class="button">Regular</button>
                        <button type="button" class="button large">Large</button>
                        <button type="button" class="button xlarge">XLarge</button>
                    </div>
                    <div class="ui-specimen-row">
                        <button type="button" class="button icon mini" aria-label="Mini icon"><PlusIcon /></button>
                        <button type="button" class="button icon small" aria-label="Small icon"><PlusIcon /></button>
                        <button type="button" class="button icon" aria-label="Regular icon"><PlusIcon /></button>
                        <button type="button" class="button icon large" aria-label="Large icon"><PlusIcon /></button>
                        <button type="button" class="button icon xlarge" aria-label="XLarge icon"><PlusIcon /></button>
                    </div>
                </div>
            </Specimen>

            <Specimen
                id="sizing-avatars"
                title="Row lock and the 8-step unified avatar scale"
                description="Four row avatars (20 / 28 / 36 / 44) lock directly to row controls, while four display avatars (64 / 96 / 160 / 320) scale geometrically — 100% native Tailwind classes across Standard and Compact."
                source="tokens.css + app.css"
                tags={['avatar', 'tailwind', 'row-lock', '64px-bridge']}
                foot={<code>Standard: 20/28/36/44/64/96/160/320 · Compact: 16/24/32/40/56/80/128/256</code>}
            >
                <AvatarBridgeSketch />

                <div class="ui-avatar-row">
                    <div class="ui-avatar-demo">
                        <span class="avatar size-2xs" aria-hidden="true">M</span>
                        <span>2xs · 20/16</span>
                    </div>
                    <div class="ui-avatar-demo">
                        <span class="avatar size-xs" aria-hidden="true">M</span>
                        <span>xs · 28/24</span>
                    </div>
                    <div class="ui-avatar-demo">
                        <span class="avatar size-sm" aria-hidden="true">M</span>
                        <span>sm · 36/32</span>
                    </div>
                    <div class="ui-avatar-demo">
                        <span class="avatar size-md" aria-hidden="true">M</span>
                        <span>md · 44/40</span>
                    </div>
                    <div class="ui-avatar-demo">
                        <span class="avatar size-lg" aria-hidden="true">M</span>
                        <span>lg · 64/56</span>
                    </div>
                    <div class="ui-avatar-demo">
                        <span class="avatar size-xl" aria-hidden="true">M</span>
                        <span>xl · 96/80</span>
                    </div>
                    <div class="ui-avatar-demo">
                        <span class="avatar size-2xl" aria-hidden="true">M</span>
                        <span>2xl · 160/128</span>
                    </div>
                </div>
                <p class="ui-compare-note">
                    <code>--avatar-3xl</code> (<code>320 / 256 px</code>) is reserved for full profile photo previews and crop modals; it scales with the same <code>.avatar.size-3xl</code> class.
                </p>
            </Specimen>

            <Specimen
                id="sizing-compare"
                title="Live side by side: standard vs compact, with token reference"
                description="Identical markup rendered side by side using Standard tokens (left) and Compact desktop tokens (right). On touch screens both columns remain touch-safe Standard."
                source="tokens.css + display.tsx"
                tags={['compact', 'standard', 'side-by-side', 'matrix']}
            >
                <div class="ui-compare">
                    <SampleDensityCard mode="standard" title="Standard (default)" badge="44 px · 16 px body" />
                    <SampleDensityCard mode="compact" title="Compact (desktop / pointer: fine)" badge="40 px · 15 px body" />
                </div>

                <div class="ui-matrix-scroll">
                    <table class="ui-matrix">
                        <thead>
                            <tr>
                                <th>Group</th>
                                <th>Token</th>
                                <th>Standard</th>
                                <th>Compact (pointer: fine)</th>
                                <th>Rationale</th>
                            </tr>
                        </thead>
                        <tbody>
                            <For each={SCALE_MATRIX}>
                                {(row) => (
                                    <tr>
                                        <td><strong>{row.group}</strong></td>
                                        <td><code>{row.token}</code></td>
                                        <td><code>{row.std}</code></td>
                                        <td><code>{row.cmp}</code></td>
                                        <td>{row.notes}</td>
                                    </tr>
                                )}
                            </For>
                        </tbody>
                    </table>
                </div>
            </Specimen>
        </>
    );
}

export const SIZING_SPECIMENS: SpecimenMeta[] = [
    SPEC_CHECK_SPECIMEN,
    {
        id: 'sizing-rationale',
        section: 'sizing',
        title: 'Sizing and scale system (standard vs compact)',
        description: 'Cross-platform sizing rationale for UNA PHP, una-rs and NEO with sketch diagrams, touch target envelopes, avatar bridge, and live Standard vs Compact comparison.',
        source: 'tokens.css + controls.css',
        tags: ['sizing', 'scale', 'compact', 'density', 'touch', 'wcag', 'avatar', 'button', 'sketch'],
        render: () => <SizingOverviewDemo />,
    },
];
