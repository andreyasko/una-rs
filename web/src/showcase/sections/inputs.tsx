import { createSignal } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../../app/api';
import { AsyncCombobox, type Option } from '../../ui/combobox';
import { TextField } from '../../ui/field-input';
import { OtpField } from '../../ui/otp-input';
import { Segmented } from '../../ui/segmented';
import { SelectField } from '../../ui/select';
import { SwitchField } from '../../ui/switch';
import { PROFILES } from '../fixtures';
import { Specimen, type SpecimenMeta } from '../specimen';

function NativeInputsDemo(): JSX.Element {
    const [val, setVal] = createSignal('rust_systems');
    const [role, setRole] = createSignal('member');

    return (
        <Specimen
            id="inputs-native"
            title="Native Fields (ui-input, textarea, select, checkbox, radio)"
            description="Standard form primitives in controls.css: 44px regular, 36px small (40/32px compact), WCAG 3:1 input border, aria-invalid error border, native accent-color checkboxes and radios."
            source="controls.css"
            tags={['ui-input', 'select', 'textarea', 'checkbox', 'radio']}
            foot={<code>.ui-input · .ui-input.small · [aria-invalid=&quot;true&quot;] · accent-color: var(--accent)</code>}
        >
            <div class="ui-compare">
                <div class="ui-specimen-stack">
                    <div class="ui-field-col">
                        <label for="demo-handle">Group handle</label>
                        <input id="demo-handle" class="ui-input" type="text" value={val()} onInput={(e) => setVal(e.currentTarget.value)} />
                    </div>
                    <div class="ui-field-col">
                        <label for="demo-small">Compact search field (.ui-input.small)</label>
                        <input id="demo-small" class="ui-input small" type="search" placeholder="Filter items…" />
                    </div>
                    <div class="ui-field-col">
                        <label for="demo-invalid">Validation error (aria-invalid)</label>
                        <input id="demo-invalid" class="ui-input" type="email" value="not-an-email" aria-invalid="true" />
                        <p class="ui-field-err">Enter a valid email address.</p>
                    </div>
                    <div class="ui-field-col">
                        <label for="demo-disabled">Disabled input</label>
                        <input id="demo-disabled" class="ui-input" type="text" value="Locked by admin" disabled />
                    </div>
                </div>

                <div class="ui-specimen-stack">
                    <div class="ui-field-col">
                        <label for="demo-select">Native select</label>
                        <select id="demo-select" class="ui-input" value={role()} onChange={(e) => setRole(e.currentTarget.value)}>
                            <option value="member">Member</option>
                            <option value="moderator">Moderator</option>
                            <option value="admin">Admin</option>
                        </select>
                    </div>
                    <div class="ui-field-col">
                        <label for="demo-bio">Textarea</label>
                        <textarea id="demo-bio" class="ui-input" rows={3} placeholder="Write a short bio…" />
                    </div>
                    <label class="ui-check-row">
                        <input type="checkbox" checked />
                        <span>Allow comments on new posts</span>
                    </label>
                    <div class="ui-specimen-row">
                        <label class="ui-check-row">
                            <input type="radio" name="demo-vis" checked />
                            <span>Public</span>
                        </label>
                        <label class="ui-check-row">
                            <input type="radio" name="demo-vis" />
                            <span>Closed</span>
                        </label>
                        <label class="ui-check-row">
                            <input type="radio" name="demo-vis" />
                            <span>Secret</span>
                        </label>
                    </div>
                </div>
            </div>
        </Specimen>
    );
}

function SdkPickersDemo(): JSX.Element {
    const [sort, setSort] = createSignal<string | null>('hot');
    const [push, setPush] = createSignal(true);
    const [otp, setOtp] = createSignal('');
    const [view, setView] = createSignal('cards');
    const [website, setWebsite] = createSignal('una.example');
    const [person, setPerson] = createSignal<Option | null>(null);

    const searchPeople = async (q: string, signal: AbortSignal): Promise<Option[]> => {
        try {
            const page = await get<Schemas['Page_ProfileRow']>(`/search/profiles?q=${encodeURIComponent(q)}&limit=6`, signal);
            if (page.items.length > 0) {
                return page.items.map((p) => ({ value: p.id, label: p.display_name, hint: p.handle ? `@${p.handle}` : undefined }));
            }
        } catch {
            // Fall back to local fixtures if unauthenticated or offline.
        }
        const needle = q.toLowerCase();
        return PROFILES.filter(
            (p) => p.display_name.toLowerCase().includes(needle) || (p.handle ?? '').toLowerCase().includes(needle),
        ).map((p) => ({ value: p.id, label: p.display_name, hint: p.handle ? `@${p.handle}` : undefined }));
    };

    return (
        <Specimen
            id="inputs-sdk"
            title="@ui-sdk/solid Inputs & Pickers (Existing + Candidates)"
            description="AsyncCombobox is already in Studio; Select, Switch, OTPInput, SegmentedControl and InputGroup are new candidates wrapped in web/src/ui/."
            source="@ui-sdk/solid/*"
            tags={['combobox', 'select', 'switch', 'otp-input', 'segmented-control', 'input']}
            foot={
                <span>
                    Selected person: <strong>{person() ? `${person()!.label} (${person()!.hint ?? person()!.value})` : 'None'}</strong>
                </span>
            }
        >
            <div class="ui-compare">
                <div class="ui-specimen-stack">
                    <AsyncCombobox
                        label="People search (AsyncCombobox — live API)"
                        placeholder="Type “maya” or “seed”…"
                        onChange={setPerson}
                        load={searchPeople}
                        text={{
                            show: 'Show matching people',
                            loading: 'Searching people…',
                            failed: 'Could not search right now.',
                            empty: (q) => `No one matched “${q}”.`,
                            prompt: 'Type a name or handle to search.',
                            count: (n) => `${n} ${n === 1 ? 'person' : 'people'} found`,
                        }}
                    />

                    <SelectField
                        label="Feed sort order (SelectField)"
                        value={sort()}
                        onValueChange={(v) => setSort(v)}
                        options={[
                            { value: 'hot', label: 'Hot & trending' },
                            { value: 'recent', label: 'Most recent' },
                            { value: 'top', label: 'Top this week' },
                            { value: 'unanswered', label: 'Unanswered discussions' },
                        ]}
                    />

                    <TextField
                        label="Custom domain (InputGroup + clear)"
                        prefix="https://"
                        value={website()}
                        onValueChange={(v) => setWebsite(v)}
                        description="Clicking the https:// prefix focuses the input; clear restores focus."
                    />
                </div>

                <div class="ui-specimen-stack">
                    <SwitchField
                        label="Real-time WebSocket updates"
                        description="Show live new-post banners and typing indicators."
                        checked={push()}
                        onCheckedChange={(v) => setPush(v)}
                    />

                    <div class="ui-field-col">
                        <label>Layout mode (SegmentedControl)</label>
                        <Segmented
                            label="Layout mode"
                            value={view()}
                            onValueChange={(v) => setView(v)}
                            options={[
                                { value: 'cards', label: 'Cards' },
                                { value: 'rows', label: 'Rows' },
                                { value: 'compact', label: 'Compact' },
                            ]}
                        />
                    </div>

                    <OtpField
                        label="Two-factor authenticator code (OTPInput)"
                        description="Supports paste (try 482-910), arrow keys, undo, and redacts in WebMCP."
                        value={otp()}
                        onValueChange={(v) => setOtp(v)}
                    />
                </div>
            </div>
        </Specimen>
    );
}

export const INPUT_SPECIMENS: SpecimenMeta[] = [
    {
        id: 'inputs-native',
        section: 'inputs',
        title: 'Native Fields (ui-input, select, textarea, checkbox, radio)',
        description: 'Plain semantic HTML inputs styled by controls.css with zero extra JS.',
        source: 'controls.css',
        tags: ['input', 'ui-input', 'select', 'textarea', 'checkbox', 'radio', 'validation'],
        render: () => <NativeInputsDemo />,
    },
    {
        id: 'inputs-sdk',
        section: 'inputs',
        title: '@ui-sdk/solid Inputs & Pickers',
        description: 'AsyncCombobox (live search), SelectField, SwitchField, SegmentedControl, InputGroup and OTPInput.',
        source: '@ui-sdk/solid/*',
        tags: ['combobox', 'select', 'switch', 'otp', '2fa', 'segmented', 'input-group'],
        render: () => <SdkPickersDemo />,
    },
];
