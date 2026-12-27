/**
 * What UNA, NEO and una-rs use for each design segment, and the common default una-rs adopts
 * (drawn by reference-table.tsx in /ui/reference and in each section).
 *
 * Baselines, 2026-12-01:
 * - UNA: ~/Projects/UNA `master` @ b97ba435c9 (Artificer + template/css/tailwind.css), measured live at
 *   yasko.local:8088; the field edge from unacms/UNA#6689 (`ui-parity-signin`), which the owner chose.
 * - NEO: ~/Projects/UNA/neo (design/styles/*.css, settings/theme/*.js), measured live at localhost:3000.
 * - una-rs before: web/src/styles/tokens.css and the controls as they were this morning, before the
 *   landing alignment.
 * Where source and live pages disagreed, the live value is written.
 *
 * Rule for the default: where UNA and NEO agree, una-rs takes it. Where they differ, the default is
 * one of their two values, named. Where all three differ, or a written una-rs rule (AGENTS.md: the
 * control ladder, the 8-step avatars) says otherwise, una-rs stays as it is and the row is the owner's.
 */
import type { SectionId } from './specimen';

/** Who changes to reach the default: neither, UNA, NEO, both, or the owner decides. */
export type Change = 'none' | 'una' | 'neo' | 'both' | 'open';

export type Row = {
    item: string;
    una: string;
    neo: string;
    before: string;
    default: string;
    change: Change;
    note?: string;
};

export type Segment = {
    id: string;
    section: Exclude<SectionId, 'all'>;
    title: string;
    summary: string;
    rows: Row[];
};

export const SEGMENTS: Segment[] = [
    {
        id: 'colors',
        section: 'tokens',
        title: 'Colour',
        summary: 'UNA and NEO share the zinc ramp, the blue step scale and translucent blocks; una-rs takes them whole.',
        rows: [
            { item: 'Page', una: '#f4f4f5 / #0a0a0c', neo: '#f4f4f5 / #0a0a0c', before: '#f7f7f8 / #0f1014', default: '#f4f4f5 / #0a0a0c', change: 'none' },
            { item: 'Block and card fill', una: 'rgba(255,255,255,.6) / rgba(39,39,42,.6)', neo: 'rgba(255,255,255,.6) / rgba(39,39,42,.6)', before: '#fefefe / #222224, opaque', default: 'rgba(255,255,255,.6) / rgba(39,39,42,.6)', change: 'none' },
            { item: 'Menu, popover, dialog', una: '#ffffff / #27272a', neo: '#ffffff / #27272a', before: '#fefefe / #222224', default: '#ffffff / #27272a', change: 'none' },
            { item: 'Field fill', una: '#ffffff / #27272a', neo: '#ffffff / #27272a', before: '#fefefe / #222224', default: '#ffffff / #27272a', change: 'none' },
            { item: 'Headings, strong text', una: '#0a0a0c / #fafafc', neo: '#0a0a0c / #fafafc', before: '#15161a / #eceef3', default: '#0a0a0c / #fafafc', change: 'none' },
            { item: 'Body text', una: '#52525b / #a1a1aa (body = meta)', neo: '#27272a / #e4e4e7 (card text)', before: '#15161a / #eceef3', default: '#3f3f46 / #d4d4d8; more contrast #18181b / #fafafa', change: 'both', note: 'WCAG AA by default (10.4:1 and 10:1) and AAA with more contrast (17.7:1 and 14:1). UNA has no step between body and meta text.' },
            { item: 'Muted text', una: '#52525b / #a1a1aa', neo: '#52525b / #a1a1aa', before: '#5d6170 / #a0a4b3', default: '#62626b / #a1a1aa; more contrast #3f3f46 / #d4d4d8', change: 'both', note: 'AA by default on every surface it sits on (4.8:1 on #e4e4e7), AAA with more contrast (8.2:1 and 7.1:1).' },
            { item: 'Label text', una: '#3f3f46 / #d4d4d8, 14px 500', neo: '#3f3f46 / #d4d4d8, 14px 500', before: 'text colour, 14px 600', default: '#3f3f46 / #d4d4d8, 14px 500', change: 'none' },
            { item: 'Divider', una: '#d4d4d8 / #3f3f46', neo: 'rgba(212,212,216,.6) / rgba(63,63,70,.6)', before: '#e2e3e8 / #3a3b3e', default: 'rgba(212,212,216,.6) / rgba(63,63,70,.6) (NEO)', change: 'una' },
            { item: 'Control edge (control-border)', una: 'gray-500 #71717a', neo: '--control-border #71717a', before: '#7a7e8c (--input-border)', default: '--control-border #71717a in both schemes: a switch off, a checkbox, a field’s ring (20%; 80% / full with more contrast)', change: 'none', note: '#6689 tried neutral-400 in dark and went back to neutral-500 (2c89639ca4).' },
            { item: 'Accent scale', una: '#eff6ff … #2563eb (600) … #172554', neo: 'the same eleven steps', before: '#3d5afe / #8c9eff, one colour', default: 'the eleven steps; a site’s accent_color replaces them', change: 'none' },
            { item: 'Primary fill, hover, pressed', una: '#2563eb, #1d4ed8, #1e40af', neo: '#2563eb, #1d4ed8, #2563eb with a scale and an overlay', before: '#3d5afe, #2f47d6, #2f47d6 (dark #8c9eff)', default: '#2563eb, #1d4ed8, #1e40af in both schemes (UNA)', change: 'neo' },
            { item: 'Text on primary', una: '#ffffff', neo: '#fafafc', before: '#ffffff / #0b0d18', default: '#ffffff in both schemes (UNA)', change: 'neo' },
            { item: 'Selected, current', una: 'rgba(191,219,254,.6) + #1d4ed8 / rgba(30,58,138,.6) + #93c5fd', neo: 'the same', before: 'accent at 12% + #2f47d6 and an accent edge', default: 'UNA’s and NEO’s fill and text, and a 1px accent edge', change: 'both', note: 'Decided 2026-12-02. The edge keeps “on” from resting on a tint alone (WCAG 1.4.11); UNA and NEO add it.' },
            { item: 'Menu row hover', una: 'rgba(10,10,12,.06) / rgba(250,250,252,.08)', neo: 'rgba(10,10,12,.06) / rgba(250,250,252,.08)', before: 'accent at 12%', default: 'rgba(10,10,12,.06) / rgba(250,250,252,.08) with 150 ms sliding glider (UNA #6817)', change: 'none' },
            { item: 'Link, hover', una: '#1d4ed8 → #1e40af / #93c5fd → #bfdbfe', neo: '#1d4ed8 / #93c5fd', before: '#2f47d6 / #a8b6ff', default: '#1d4ed8 → #1e40af / #93c5fd → #bfdbfe', change: 'none' },
            { item: 'Danger fill, text on it', una: 'no fill', neo: '#e11d48 + #ffffff / #e11d48 + #0a0a0c', before: '#c62f3b + #ffffff / #ff7a85 + #1a0b0d', default: '#e11d48 + #ffffff in both schemes (NEO light)', change: 'both', note: 'White on #e11d48 is 4.7:1; NEO’s dark #0a0a0c on it is 4.2:1.' },
            { item: 'Danger text', una: '#dc2626 / #f87171', neo: '#e11d48', before: '#c62f3b / #ff7a85', default: '#dc2626 / #f87171 (UNA)', change: 'neo', note: '#e11d48 is 3.2:1 on #27272a in dark.' },
            { item: 'Danger text on its tint', una: 'none', neo: 'none', before: '#dc2626 on red at 12%: 4.0:1', default: '#b91c1c / #fca5a5 (--danger-text): 4.9:1 / 9.1:1', change: 'both', note: 'Decided 2026-12-02. A form’s error, a destructive menu row hovered.' },
            { item: 'Needs attention', una: 'none', neo: 'none', before: 'none (danger red, or orange)', default: '#92400e / #fcd34d on amber at 14% (--attention): 5.6:1 / 7.9:1', change: 'both', note: 'Decided 2026-12-02. For what needs a look but isn’t danger: an open decision, something switched off.' },
            { item: 'Success', una: 'no token; #22c55e dot', neo: '#047857 / #6ee7b7', before: '#187a42 / #5fd394', default: '#047857 / #6ee7b7 (NEO)', change: 'una' },
            { item: 'Focus ring', una: '2px #2563eb, 2px offset / #60a5fa', neo: '2px #2563eb, no offset / #3b82f6; buttons 3px at 80%', before: '2px accent, 2px offset', default: '2px solid, 2px offset; #2563eb / #3b82f6', change: 'both', note: 'Fields draw their own (Inputs).' },
        ],
    },
    {
        id: 'type',
        section: 'tokens',
        title: 'Type',
        summary: 'One system stack and one scale already; una-rs’s page and block titles were smaller.',
        rows: [
            { item: 'Family', una: 'ui-sans-serif, system-ui, -apple-system, Segoe UI, Roboto…', neo: 'the same system stack', before: 'system-ui, -apple-system, Segoe UI, Roboto, Noto…', default: 'the system stack, with Noto for Arabic and Hebrew', change: 'none' },
            { item: 'Body', una: '16px / 24px', neo: '16px / 24px', before: '16px / 24px', default: '16px / 24px', change: 'none' },
            { item: 'Page title', una: '36px / 1.25, 700, −0.025em', neo: '36px, 700, tight', before: '24px, 700', default: '36px / 1.25, 700, −0.025em (30px compact)', change: 'none' },
            { item: 'Block title', una: '20px / 28px, 600, −0.025em', neo: '20px / 28px, 600', before: '18px, 600', default: '20px / 28px, 600, −0.025em', change: 'none' },
            { item: 'Dialog title', una: '18–20px, 600', neo: '18px / 28px, 600', before: '18px', default: '18px / 28px, 600', change: 'none' },
            { item: 'Small, extra small', una: '14/20, 12/16', neo: '14/20, 12/16', before: '14, 12', default: '14/20, 12/16', change: 'none' },
            { item: 'Button labels', una: '12 · 14 · 16 · 16 · 18, 500', neo: '12 · 14 · 16 · 16 · 18, 500', before: '12 · 14 · 16 · 16 · 18, 600', default: '12 · 14 · 16 · 16 · 18, 500; a count on a button stays 600', change: 'none', note: 'UNA and NEO moved to 500 in unacms/UNA#6689 (ea1b25025c).' },
            { item: 'Menu row label', una: '14px 500 #52525b / #a1a1aa', neo: '14px 500 #52525b / #a1a1aa', before: '16px 400, text colour', default: '14px 500 #52525b / #a1a1aa', change: 'none' },
        ],
    },
    {
        id: 'radius',
        section: 'tokens',
        title: 'Corners',
        summary: 'UNA’s radius variables and NEO’s theme agree but for the largest button and dialogs.',
        rows: [
            { item: 'Buttons: mini, small, regular, large, xlarge', una: '6 · 10 · 12 · 12 · 14', neo: '6 · 10 · 12 · 12 · 16', before: '6 · 8 · 10 · 12 · 14', default: '6 · 10 · 12 · 12 · 14 (UNA)', change: 'neo' },
            { item: 'Fields (small)', una: '12 (10)', neo: '12 (10)', before: '10 (8)', default: '12 (10)', change: 'none' },
            { item: 'Block, card', una: '20, 20 (16 compact)', neo: '20, 20 (16 compact)', before: '16', default: '20, 20 (16 compact, UNA #6840)', change: 'none' },
            { item: 'Menu, its rows', una: '20, 12 (16, 10 compact)', neo: '20, 12', before: '10, 8', default: '20, 12 (16, 10 compact)', change: 'none' },
            { item: 'Dialog', una: '24 (20 compact)', neo: '24', before: '14', default: '24 (20 compact)', change: 'none' },
            { item: 'Pills: chips, icon and header buttons', una: '9999', neo: '9999', before: '999; icon buttons square', default: '9999', change: 'none' },
            { item: 'Avatar', una: 'circle', neo: 'circle', before: 'circle', default: 'circle', change: 'none' },
            { item: 'Tooltip', una: '6', neo: 'pill (button tooltip), 8 (theme tooltip)', before: '8', default: '8 (NEO’s theme tooltip)', change: 'una' },
        ],
    },
    {
        id: 'shadow',
        section: 'tokens',
        title: 'Shadows',
        summary: 'The block, card and popover stacks are the same in UNA and NEO, to the decimal.',
        rows: [
            { item: 'Block', una: 'inset rim .5 + six drops (18px 47px .03 … 0.5px 1.3px .01)', neo: 'the same', before: '0 1px 2px −1px .06, 0 2px 4px .04', default: 'UNA’s rim and six drops; dark rim .024', change: 'none' },
            { item: 'Card', una: 'inset rim .5, 0 1px 8px −1px .1, ring .025', neo: 'the same', before: 'as the block', default: 'the same', change: 'none' },
            { item: 'Menu, popover', una: 'ring .05, 0 4px 6px −2px .05, 0 12px 24px −4px .1', neo: 'the same', before: '0 12px 32px .14, 0 2px 6px .08 and a 1px line', default: 'shadow-only (border: 0); dark: inset white .1 + 0 12px 24px −4px .5', change: 'none' },
            { item: 'Dialog', una: '0 24px 64px .22; backdrop black/45% (dark black/72%) + 2px blur', neo: 'the same', before: 'as the menu', default: 'shadow-only --shadow-modal + scrim (black/45% / black/72%)', change: 'none' },
            { item: 'Header edge', una: '0 1px 2px .05 (site); three layers (app layout)', neo: 'inset −1px white .5, 0 1px 8px −1px .1, 0 1px 0 .025', before: 'a 1px line', default: 'NEO’s three layers', change: 'una' },
        ],
    },
    {
        id: 'motion',
        section: 'tokens',
        title: 'Motion',
        summary: 'The easing is already shared; durations settle at 150, 200 and 250 ms.',
        rows: [
            { item: 'Easing', una: 'cubic-bezier(.22,1,.36,1) (menus, popups)', neo: 'cubic-bezier(.22,1,.36,1) (menus)', before: 'cubic-bezier(.22,1,.36,1)', default: 'cubic-bezier(.22,1,.36,1)', change: 'none' },
            { item: 'Colour changes', una: '150ms', neo: '150ms (menus), 200ms (buttons)', before: '120ms', default: '150ms', change: 'none' },
            { item: 'Controls', una: '300ms', neo: '200ms', before: '200ms', default: '200ms (NEO)', change: 'una' },
            { item: 'Popups opening', una: '250ms, scale .97 → 1', neo: '200–300ms', before: '280ms', default: '250ms (UNA)', change: 'none' },
        ],
    },
    {
        id: 'spacing',
        section: 'sizing',
        title: 'Spacing and chrome',
        summary: 'UNA and NEO share a 64px header, 16px block padding and a 256px sidebar.',
        rows: [
            { item: 'Block padding, gap between blocks', una: '16, 16', neo: '16, 16', before: '20, 24', default: '16, 16 (12, 12 compact)', change: 'none' },
            { item: 'Step', una: '4px', neo: '4px', before: '4 · 8 · 12 · 16 · 24 · 32 · 48', default: 'the same steps', change: 'none' },
            { item: 'Header', una: '64px, white at 60% + blur(16px)', neo: '64px, card at 60% + blur(16px)', before: '56px, page at 86% + blur(10px), a line under it', default: '64px (56 compact), white or #27272a at 60%, blur(16px)', change: 'none' },
            { item: 'Header and rail items', una: '44px, 12 corners, 16px 500; current in the selected colours', neo: 'the same', before: '40px, 10 corners', default: 'the same as UNA and NEO', change: 'none' },
            { item: 'Sidebar, narrow', una: '256, 64', neo: '256, 64', before: '232, 64', default: '256, 64', change: 'none' },
            { item: 'Reading column', una: 'page 1280', neo: 'page 1440, feed 768', before: '720', default: '768 (NEO’s feed)', change: 'none', note: 'UNA has no column of its own; its page width is a Designer setting.' },
        ],
    },
    {
        id: 'buttons',
        section: 'buttons',
        title: 'Buttons',
        summary: 'Secondary is an 8% ink tint without an edge in both; una-rs’s outlined button goes. The ladder stays +8, ending at 60.',
        rows: [
            { item: 'Heights', una: '28 · 36 · 44 · 52 · 64 (Studio 60)', neo: '28 · 36 · 44 · 52 · 64', before: '28 · 36 · 44 · 52 · 60', default: '28 · 36 · 44 · 52 · 60', change: 'both', note: 'Decided 2026-12-02. AGENTS.md’s +8 ladder; UNA’s site and NEO move xlarge from 64 to 60, as Studio has it.' },
            { item: 'Side padding', una: '10 · 12 · 16 · 24 · 32', neo: '10 · 12 · 16 · 24 · 32', before: '10 · 12 · 16 · 20 · 28', default: '10 · 12 · 16 · 24 · 32', change: 'none' },
            { item: 'Icon', una: '16 · 20 · 24 · 24 · 28', neo: '16 · 20 · 24 · 24 · 28', before: '16 · 18 · 20 · 24 · 28', default: '16 · 20 · 24 · 24 · 28', change: 'none' },
            { item: 'Secondary', una: 'ink 8% → 12%, #3f3f46 → #18181b, no edge', neo: 'the same (“bordered”)', before: 'surface + 1px #c9cbd3 line', default: 'ink 8% → 12% hovered; #3f3f46 → #18181b / #d4d4d8 → #f4f4f5', change: 'none' },
            { item: 'Secondary pressed', una: 'ink 12% at opacity .5', neo: 'ink 12% + overlay .18 + scale', before: 'a darker surface, moved 1px', default: 'ink 16%, one step past hovered, and the press scale', change: 'both', note: 'Decided 2026-12-02.' },
            { item: 'Ghost', una: 'plain: no fill in any state', neo: 'none → 8% → 12% (“borderless”)', before: 'none → surface-2', default: 'none → 8% → 12% (NEO)', change: 'una' },
            { item: 'Danger', una: 'none', neo: '#e11d48 fill', before: '#c62f3b fill', default: '#e11d48, hover and pressed mixed toward ink', change: 'una' },
            { item: 'Link', una: '#1d4ed8', neo: 'accent text, 500', before: 'accent text, inherited weight', default: 'accent text, 500 (NEO)', change: 'none' },
            { item: 'Pressed', una: 'opacity .5', neo: 'scale .98 (mouse), 1.1 (touch), overlay .18', before: 'moves 1px down', default: 'one step darker, and 0.96 of its size for 150 ms; the darker step alone with motion reduced', change: 'both', note: 'Decided 2026-12-02. UNA’s fade reads as disabled; NEO’s 1.1 on touch grows a button under the finger.' },
            { item: 'Disabled', una: 'ink 4% fill, #a1a1aa text', neo: 'opacity .5', before: 'opacity .5', default: 'opacity .5 (NEO)', change: 'una' },
            { item: 'Icon buttons', una: 'round', neo: 'round (circle)', before: 'square, 10 corners', default: 'round', change: 'none' },
            { item: 'Header buttons', una: '44px pills, secondary; the sign-up primary', neo: 'the same on desktop; glass on phones', before: 'search as an outlined field, sign-in primary', default: '44px secondary pills; the one call to action primary', change: 'none' },
        ],
    },
    {
        id: 'inputs',
        section: 'inputs',
        title: 'Fields',
        summary: 'The field edge is a soft box-shadow ring of control-border, 3:1 with Increase contrast (unacms/UNA#6692), chosen by the owner; the rest UNA and NEO already share.',
        rows: [
            { item: 'Height (small)', una: '52 (36)', neo: '52 (36)', before: '44 (36)', default: '52 (36); 48 (32) compact', change: 'none' },
            { item: 'Side padding', una: '16', neo: '15 + 1px border', before: '12', default: '16 including a 1px transparent border', change: 'none' },
            { item: 'Edge', una: 'master: inset ring black/10, white/5', neo: '1px border black/10, white/5', before: '1px #7a7e8c border', default: 'box-shadow: a 1px ring of control-border #71717a at 20%; with more contrast 80% (full in dark); border transparent', change: 'both', note: 'The owner’s choice in unacms/UNA#6692 (35f49f5e98): soft by default (about 1.3:1), 3:1 (3.3:1 on white, 3.1:1 on #27272a) with Increase contrast or the device’s prefers-contrast: more. Each mix is a theme colour, which iOS draws in a box-shadow. Both, and the earlier takes, are in “Field edge” below.' },
            { item: 'Increase contrast, Reduce motion', una: 'per device (bx-contrast, bx-motion); footer Accessibility popup and Your account', neo: 'per device; Preferences (dashboard, native drawer)', before: 'none; the device’s prefers-reduced-motion only', default: 'per device (una.contrast, una.motion) as data-contrast="more|less" and data-motion="reduce|full" on <html>, set before paint; switches in the footer’s and the account menu’s Accessibility menu, the Display popover and Settings → Account', change: 'none', note: 'Each switch shows what applies now, the choice or else the device’s, and keeps the opposite when turned, so Off wins over the device’s prefers-contrast: more and prefers-reduced-motion: reduce.' },
            { item: 'Focus', una: 'inset #2563eb + 3px halo at 25% / #3b82f6', neo: 'the same', before: '2px outline, 2px offset', default: 'the same', change: 'none' },
            { item: 'Invalid', una: 'warning text only', neo: 'danger ring + 3px danger halo at 25%', before: 'danger border', default: 'danger ring; with the halo when focused (NEO)', change: 'una' },
            { item: 'Placeholder', una: '#52525b / #a1a1aa', neo: '#52525b / #a1a1aa', before: 'the browser’s', default: '#8e8e97 / #71717a; more contrast #71717a / #8e8e97', change: 'both', note: 'Fainter than meta text, as it only shows an example and the label names the field: 3.3:1 and 3.1:1, over 3:1; 4.8:1 and 4.6:1 (AA) with more contrast.' },
            { item: 'Disabled', una: 'no style', neo: '#e4e4e7 fill, muted text, no edge', before: 'opacity .6', default: '#e4e4e7 / #3f3f46, muted text, no edge (NEO)', change: 'una' },
            { item: 'Label', una: '14px 500 #3f3f46', neo: '14px 500 #3f3f46', before: '14px 600', default: '14px 500 #3f3f46 / #d4d4d8', change: 'none' },
            { item: 'Switch', una: '44 × 24, 20 knob; off #71717a', neo: '56 × 28, 20 × 28 thumb', before: '44 × 24; off the hover fill with an edge', default: '44 × 24, 20 knob, off #71717a (UNA)', change: 'neo' },
            { item: 'Checkbox, radio', una: '24px, 2px #71717a, 4 corners', neo: '20px, 1px #71717a, 6 corners; radio 2px', before: 'the browser’s, accent-colored', default: '20px, 2px #71717a edge, 6 corners (radio round); checked: accent fill, white tick', change: 'both', note: 'Decided 2026-12-02. NEO’s size, UNA’s edge (3:1 for WCAG 1.4.11); the system’s own in forced colours.' },
        ],
    },
    {
        id: 'avatars',
        section: 'avatars',
        title: 'Avatars',
        summary: 'All round. The steps differed in all three; una-rs’s written 8 steps are the scale.',
        rows: [
            { item: 'Steps', una: '32 · 44 · 96 · 192', neo: '16 · 20 · 24 · 32 · 36 · 44 · 48 · 56 · 96 · 160 · 320', before: '20 · 28 · 36 · 44 · 64 · 96 · 160 · 320', default: '20 · 28 · 36 · 44 · 64 · 96 · 160 · 320 (AGENTS.md)', change: 'both', note: 'Decided 2026-12-02. 20–44 sit on the control ladder. NEO has no 28 or 64; UNA’s 32 maps to 36 and its 192 to 160.' },
            { item: 'Shape', una: 'circle', neo: 'circle, inset ring black/5', before: 'circle', default: 'circle', change: 'none' },
        ],
    },
    {
        id: 'blocks',
        section: 'cards',
        title: 'Blocks and cards',
        summary: 'The same block in both, to the shadow.',
        rows: [
            { item: 'Block', una: '22 corners, 16 padding, white at 60%, no edge', neo: 'the same', before: '16 corners, 20 padding, opaque', default: 'the same as UNA and NEO', change: 'none' },
            { item: 'Block title', una: '20px / 28px 600', neo: '20px / 28px 600', before: '18px 600', default: '20px / 28px 600', change: 'none' },
            { item: 'Card (in a block)', una: '20 corners, card shadow', neo: '20 corners, card shadow', before: 'as the block', default: '20 corners, card shadow (--radius-box, --shadow-box)', change: 'none', note: 'Tokens only: una-rs has no card inside a block yet.' },
        ],
    },
    {
        id: 'overlays',
        section: 'overlays',
        title: 'Menus, dialogs, tooltips, toasts',
        summary: 'Menus match; dialogs differ in width; tooltips and toasts take UNA’s look.',
        rows: [
            { item: 'Menu', una: '20 corners, 8 inset, 44px rows (12 corners), 224 wide', neo: 'the same, 256 wide', before: '10 corners, 4 inset, about 36px rows, a 1px line', default: '20 corners, 8 inset, 44px rows (40 compact), 224 wide (UNA); the account menu 256 (NEO), 20px icons (18 compact)', change: 'neo' },
            { item: 'Current menu row', una: '#dbeafe + #1d4ed8 / #1e3a8a + #93c5fd', neo: 'the same (bg-accent)', before: 'accent at 12%', default: 'the same', change: 'none' },
            { item: 'Dialog', una: '512 wide, 16 padding', neo: '768 wide, 16 padding', before: '420 wide, 24 padding', default: '512 wide, 16 padding (UNA)', change: 'neo' },
            { item: 'Backdrop', una: '#52525b at .75 / #0a0a0c at .75', neo: 'page at .95', before: 'rgb(10 12 20 / .4) / black .6', default: '#52525b at .75 / #0a0a0c at .75 (UNA)', change: 'neo' },
            { item: 'Tooltip', una: '#18181b, white, 12px 500, 6 corners', neo: 'popover pill, 14px', before: 'ink on page colour, 12px 500, 8 corners', default: '#18181b, white, 12px 500, 8 corners, in both schemes', change: 'both', note: 'Decided 2026-12-02. UNA’s, with una-rs’s 8 corners; NEO’s pill reads as a menu.' },
            { item: 'Toast', una: 'popover surface, 256 wide, bottom right', neo: 'primary pill', before: 'ink box, bottom right', default: 'popover surface and shadow, 20 corners, 320 wide, bottom right (across the bottom on phones); a tick or a cross icon; an error stays until closed', change: 'both', note: 'Decided 2026-12-02.' },
        ],
    },
    {
        id: 'tabs',
        section: 'overlays',
        title: 'Tabs',
        summary: 'Underline tabs and segmented controls exist in both; UNA’s are the default where they differ.',
        rows: [
            { item: 'Underlined tabs', una: '14px 500; current #1d4ed8 with a 2px #3b82f6 line', neo: '3px line in the ring colour', before: '14px; current ink 600 with a 2px accent line', default: '14px 500; current #1d4ed8 / #93c5fd, 2px #3b82f6 line (UNA)', change: 'neo' },
            { item: 'Segmented', una: '36px track ink 5%, 10px scaled corners, 4px inset, 6px inner white plate', neo: '36px track, 10px corners, 6px inner plate', before: '44px track, 36px items', default: '36px track (ink 5%, 10px scaled outer / 6px inner), 28px segments, 14px/20px medium, 16px icons', change: 'none' },
        ],
    },
    {
        id: 'chips',
        section: 'buttons',
        title: 'Chips and badges',
        summary: 'A label is NEO’s square-cornered badge; a filter is a pill on the secondary fill.',
        rows: [
            { item: 'Static chip', una: 'pill, 14px, #d4d4d8 fill', neo: 'badge: 28px, 8 corners, 14px 500, #e4e4e7', before: 'pill, 22px, 12px 600, hover fill', default: 'badge: 28px, 8 corners, 14px 500, #e4e4e7 / #3f3f46 (NEO)', change: 'una', note: 'Decided 2026-12-02.' },
            { item: 'Filter chip', una: 'token chip 32px, 20 corners, #e4e4e7', neo: 'small secondary button, 36px, 10 corners', before: 'pill, 36px, surface + line', default: '36px pill on ink 8% → 12% → 16%; on: the accent tint and edge', change: 'both', note: 'Decided 2026-12-02. A pill reads as a filter, the badge’s corners as a label.' },
        ],
    },
];
