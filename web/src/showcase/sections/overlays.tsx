import { createSignal, For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { notify } from '../../app/notify';
import { DisclosureList } from '../../ui/accordion';
import { CommandPalette, type CommandSection } from '../../ui/command';
import { coverCrop } from '../../compose/crop';
import { Prompt, Sheet } from '../../ui/dialog';
import { cellProps, Grid } from '../../ui/grid';
import { Menu, type MenuEntry } from '../../ui/menu';
import { Popover } from '../../ui/popover';
import { Tip } from '../../ui/tooltip';
import { Specimen, type SpecimenMeta } from '../specimen';
import { Icon } from '../../frame/icon';
import { ACCOUNT_MENU_SPECIMEN } from './account-menu';
import { REACTIONS_SPECIMEN } from './reactions';
import { SCROLL_SPECIMEN } from './scroll';
import { SIDE_MENU_SPECIMEN } from './side-menu';

const PALETTE_SECTIONS: CommandSection[] = [
    {
        label: 'Navigate',
        items: [
            { value: 'go:/', label: 'Home feed', hint: 'G H', keywords: ['timeline'] },
            { value: 'go:/groups', label: 'Community groups', hint: 'G G', keywords: ['clubs'] },
            { value: 'go:/people', label: 'People directory', hint: 'G P', keywords: ['members'] },
        ],
    },
    {
        label: 'Actions',
        items: [
            { value: 'act:toast', label: 'Send a demo notification toast', keywords: ['alert', 'message'] },
            { value: 'act:theme', label: 'Toggle color theme', keywords: ['dark', 'light'] },
        ],
    },
];

/** A picture to place: taller than its frame, in bands, so a move shows. */
async function samplePicture(): Promise<File> {
    const canvas = document.createElement('canvas');
    canvas.width = 900;
    canvas.height = 1200;
    const context = canvas.getContext('2d')!;
    for (let row = 0; row < 12; row++) {
        for (let column = 0; column < 9; column++) {
            context.fillStyle = `hsl(${row * 30} 55% ${38 + column * 4}%)`;
            context.fillRect(column * 100, row * 100, 100, 100);
        }
    }
    const blob = await new Promise<Blob>((resolve, reject) => canvas.toBlob((b) => (b ? resolve(b) : reject(new Error('no picture'))), 'image/png'));
    return new File([blob], 'sample.png', { type: 'image/png' });
}

function OverlaysDemo(): JSX.Element {
    const crop = coverCrop();
    let cropButton: HTMLButtonElement | undefined;
    const placeCover = async () => {
        const kept = await crop.ask(await samplePicture(), cropButton);
        setLastEvent(kept ? `Cover placed → ${kept.name}, ${Math.round(kept.size / 1024)} KB` : 'Cover given up');
    };
    const [promptOpen, setPromptOpen] = createSignal(false);
    const [sheetOpen, setSheetOpen] = createSignal(false);
    const [paletteOpen, setPaletteOpen] = createSignal(false);
    const [menuProfile, setMenuProfile] = createSignal('maya');
    const [digest, setDigest] = createSignal(true);
    const [lastEvent, setLastEvent] = createSignal('Try opening any dialog, sheet, menu, popover, palette or toast.');

    const menuEntries = (): MenuEntry[] => [
        { kind: 'link', href: '/people', label: 'People directory', icon: () => <Icon name="users" />, count: 111 },
        { kind: 'link', href: '/groups', label: 'Groups', icon: () => <Icon name="users-round" />, count: 28 },
        { kind: 'separator' },
        {
            kind: 'choice',
            name: 'acting_as',
            label: 'Acting as',
            value: menuProfile(),
            options: [
                { value: 'maya', label: 'Maya Chen', hint: '@maya_chen' },
                { value: 'grid', label: 'Open Grid Lab', hint: 'Organization' },
            ],
        },
        { kind: 'separator' },
        { kind: 'check', name: 'digest', label: 'Weekly digest', icon: () => <Icon name="mail" />, checked: digest() },
        { kind: 'separator' },
        { kind: 'action', value: 'mute', label: 'Mute notifications', icon: () => <Icon name="bell" /> },
        { kind: 'action', value: 'leave', label: 'Leave group', icon: () => <Icon name="log-out" />, destructive: true },
    ];

    const gridRows = [
        { name: 'Create posts', member: true, mod: true, admin: true },
        { name: 'Pin discussions', member: false, mod: true, admin: true },
        { name: 'Manage roles', member: false, mod: false, admin: true },
    ];

    return (
        <>
            <Specimen
                id="overlays-dialogs"
                title="Dialogs, sheets, menus, popovers, palette and toasts"
                description="All six interactive @ui-sdk/solid wrappers already running in una-rs, plus Tooltip and Accordion candidates."
                source="@ui-sdk/solid/*"
                tags={['dialog', 'sheet', 'menu', 'popover', 'command', 'toast', 'tooltip']}
                foot={<span data-ui="overlays-last">Last interaction: <strong>{lastEvent()}</strong></span>}
            >
                <div class="ui-specimen-row">
                    <button type="button" class="button primary" onClick={() => setPromptOpen(true)}>
                        Open Prompt (Dialog)
                    </button>
                    <button type="button" class="button" onClick={() => setSheetOpen(true)}>
                        Open Sheet (Bottom Drawer)
                    </button>
                    <button type="button" class="button" data-ui="overlays-cover-crop" ref={(el: HTMLButtonElement) => (cropButton = el)} onClick={() => void placeCover()}>
                        Adjust a cover
                    </button>
                    <button type="button" class="button" onClick={() => setPaletteOpen(true)}>
                        Open Command Palette
                    </button>
                    <Menu
                        trigger="Menu ▾"
                        triggerClass="button"
                        pendingLabel="Working…"
                        entries={menuEntries()}
                        onAction={(v) => {
                            setLastEvent(`Menu action: ${v}`);
                        }}
                        onChoice={(_n, v) => {
                            setMenuProfile(v);
                            setLastEvent(`Switched profile choice → ${v}`);
                        }}
                        onCheck={(_n, on) => {
                            setDigest(on);
                            setLastEvent(`Weekly digest ${on ? 'on' : 'off'}`);
                        }}
                    />
                    <Popover trigger="Display popover" triggerClass="button" title="Quick display options">
                        <p class="ui-compare-note">Top-layer popover with automatic collision flipping, focus return, and Escape dismissal.</p>
                        <div class="ui-specimen-row">
                            <button
                                type="button"
                                class="button small primary"
                                onClick={() => {
                                    notify({ kind: 'info', title: 'Display saved', description: 'Your layout preference was updated.' });
                                    setLastEvent('Popover action triggered toast');
                                }}
                            >
                                Apply and show a toast
                            </button>
                        </div>
                    </Popover>
                    <button
                        type="button"
                        class="button ghost"
                        onClick={() => {
                            notify({ kind: 'info', title: 'Draft saved', description: 'Stored locally and synced to Postgres.' });
                            setLastEvent('Fired info toast');
                        }}
                    >
                        Info toast
                    </button>
                    <button
                        type="button"
                        class="button ghost"
                        onClick={() => {
                            notify({ kind: 'success', title: 'Changes saved' });
                            setLastEvent('Fired success toast');
                        }}
                    >
                        Success toast
                    </button>
                    <button
                        type="button"
                        class="button ghost"
                        onClick={() => {
                            notify({ kind: 'error', title: 'Connection lost', description: 'Writes are queued offline until you reconnect. This stays until you close it.' });
                            setLastEvent('Fired error toast');
                        }}
                    >
                        Error toast
                    </button>
                    <Tip text="Open command palette" shortcut="mod+k" onClick={() => setPaletteOpen(true)}>
                        Hover or focus for a tooltip
                    </Tip>
                </div>

                {crop.Dialog()}
                <Prompt
                    open={promptOpen()}
                    title="Confirm sensitive change"
                    description="Prompt sets dismissible={false} so clicking outside never drops unsaved work. Press Escape or Cancel to dismiss."
                    closeLabel="Close dialog"
                    onDismiss={(reason) => {
                        setPromptOpen(false);
                        setLastEvent(`Prompt dismissed (${reason})`);
                    }}
                >
                    <div class="ui-specimen-row">
                        <button
                            type="button"
                            class="button primary"
                            onClick={() => {
                                setPromptOpen(false);
                                setLastEvent('Prompt confirmed');
                            }}
                        >
                            Confirm
                        </button>
                        <button
                            type="button"
                            class="button"
                            onClick={() => {
                                setPromptOpen(false);
                                setLastEvent('Prompt cancelled');
                            }}
                        >
                            Cancel
                        </button>
                    </div>
                </Prompt>

                <Sheet
                    open={sheetOpen()}
                    title="Quick actions"
                    closeLabel="Close sheet"
                    onOpenChange={(open) => {
                        setSheetOpen(open);
                        if (!open) setLastEvent('Sheet closed');
                    }}
                >
                    <div class="ui-specimen-stack">
                        <p class="ui-compare-note">Uses @ui-sdk/solid/dialog with presentation=&quot;sheet&quot; for mobile drawers and reactors lists.</p>
                        <button type="button" class="button wide" onClick={() => setSheetOpen(false)}>
                            Share link
                        </button>
                        <button type="button" class="button wide danger" onClick={() => setSheetOpen(false)}>
                            Report content
                        </button>
                    </div>
                </Sheet>

                <CommandPalette
                    open={paletteOpen()}
                    onOpenChange={setPaletteOpen}
                    sections={PALETTE_SECTIONS}
                    searchable={(q) => q.trim().length >= 2}
                    text={{
                        title: 'Command palette',
                        input: 'Search commands',
                        placeholder: 'Jump to a page or run an action…',
                        searching: 'Searching…',
                        failed: 'Search failed',
                        prompt: 'Type at least 2 characters to search',
                        count: (n) => `${n} matching commands`,
                        empty: (q) => `No commands match “${q}”`,
                        pending: 'Running command…',
                    }}
                    onRun={(val) => {
                        setPaletteOpen(false);
                        setLastEvent(`Palette ran: ${val}`);
                        if (val === 'act:toast') notify({ kind: 'info', title: 'Ran from palette', description: 'CommandPalette executed act:toast.' });
                    }}
                />
            </Specimen>

            <Specimen
                id="overlays-tabs-accordion"
                title="Accordion (@ui-sdk/solid/accordion)"
                description="The Accordion candidate. Tabs have a section of their own: /ui/tabs."
                source="@ui-sdk/solid/accordion"
                tags={['accordion', 'disclosure']}
            >
                <div class="ui-compare">
                    <div class="ui-compare-col">
                        <h3>Accordion (candidate)</h3>
                        <DisclosureList
                            defaultValue={['csp']}
                            items={[
                                { value: 'csp', title: 'How does CSP work with UI SDK?', content: 'An empty <meta property="csp-nonce"> in index.html switches UI SDK to adoptedStyleSheets, compatible with style-src \'self\'.' },
                                { value: 'budget', title: 'Why keep UI SDK lazy?', content: 'The first load and the takeover of a rendered page have budgets, which `npm run budget` checks; keeping wrappers behind lazy routes or intent keeps first paint fast.' },
                                { value: 'mcp', title: 'Can agents inspect closed sections?', content: 'Yes — UI SDK\'s agent bridge exposes accordion sections and can expand them when acting on a nested control.' },
                            ]}
                        />
                    </div>
                </div>
            </Specimen>

            <Specimen
                id="overlays-grid"
                title="Keyboard data grid (ui/grid.tsx, custom plain Solid)"
                description="UI SDK has no data grid, so una-rs ships a lightweight 0.8 KB APG grid in src/ui/grid.tsx (Tab enters once; arrow keys, Home/End, Ctrl+Home/End navigate cells)."
                source="src/ui/grid.tsx (custom)"
                tags={['grid', 'APG', 'keyboard', 'Studio']}
            >
                <Grid label="Role permissions sample" columns={4}>
                    <thead>
                        <tr>
                            <th>Permission</th>
                            <th>Member</th>
                            <th>Moderator</th>
                            <th>Admin</th>
                        </tr>
                    </thead>
                    <tbody>
                        <For each={gridRows}>
                            {(row, r) => (
                                <tr>
                                    <th scope="row">
                                        <span class="perm-name" {...cellProps(r(), 0)}>
                                            {row.name}
                                        </span>
                                    </th>
                                    <td>
                                        <button type="button" class="perm-cell" {...cellProps(r(), 1)} aria-pressed={row.member ? 'true' : 'false'}>
                                            {row.member ? '✓' : '—'}
                                        </button>
                                    </td>
                                    <td>
                                        <button type="button" class="perm-cell" {...cellProps(r(), 2)} aria-pressed={row.mod ? 'true' : 'false'}>
                                            {row.mod ? '✓' : '—'}
                                        </button>
                                    </td>
                                    <td>
                                        <button type="button" class="perm-cell" {...cellProps(r(), 3)} aria-pressed={row.admin ? 'true' : 'false'}>
                                            {row.admin ? '✓' : '—'}
                                        </button>
                                    </td>
                                </tr>
                            )}
                        </For>
                    </tbody>
                </Grid>
            </Specimen>
        </>
    );
}

export const OVERLAY_SPECIMENS: SpecimenMeta[] = [
    ACCOUNT_MENU_SPECIMEN,
    SIDE_MENU_SPECIMEN,
    SCROLL_SPECIMEN,
    REACTIONS_SPECIMEN,
    {
        id: 'overlays-dialogs',
        section: 'overlays',
        title: 'Dialogs, sheets, menus, popovers, palette, toasts, accordion and grid',
        description: 'Interactive demos of every overlay, menu, tooltip, disclosure and keyboard data grid.',
        source: '@ui-sdk/solid/* + ui/grid.tsx',
        tags: ['dialog', 'prompt', 'sheet', 'menu', 'popover', 'palette', 'command', 'toast', 'tooltip', 'accordion', 'grid'],
        render: () => <OverlaysDemo />,
    },
];
