import { createSignal } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../../app/api';
import { AsyncCombobox, type Option } from '../../ui/combobox';
import { TextField } from '../../ui/field-input';
import { ChoiceControl, DateControl, PasswordControl, type Size, TextControl } from '../../ui/form-controls';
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
            title="Native fields (ui-input, textarea, select, checkbox, radio)"
            description="Standard form primitives in controls.css: 52px regular with 12px corners and a soft box-shadow ring of --control-border (20%; 3:1 or more with Increase contrast, unacms/UNA#6692), 36px small (48/32px compact); focus draws a full accent ring with a 3px halo, aria-invalid a red ring; native accent-color checkboxes and radios."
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
            title="@ui-sdk/solid inputs and pickers (existing and candidates)"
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
                        <span class="ui-field-label">Layout mode</span>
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

/** The form fields the sign-up pages draw (ui/form-controls.tsx): each states its rules and checks them as it is filled in. */
function FormFieldsDemo(): JSX.Element {
    const rule = { label: 'At least 10 characters', test: (v: string) => v.length >= 10 };
    return (
        <Specimen
            id="inputs-form"
            title="Form fields (TextControl, PasswordControl, ChoiceControl, DateControl)"
            description="UI SDK's Field around Input, PasswordInput, Select and DatePicker: an example in each, a password's rules checked as it is typed, the app's select and calendar with Lucide icons. Press Check to see the browser's checks said in place."
            source="ui/form-controls.tsx"
            tags={['form', 'field', 'password', 'date-picker', 'calendar', 'select', 'validation', 'placeholder']}
        >
            <form class="ui-specimen-stack" onSubmit={(e) => e.preventDefault()}>
                <TextControl id="demo-form-email" name="email" label="Email" type="email" placeholder="name@example.com" required problems={{ valueMissing: 'Fill this in.', typeMismatch: 'Enter an email address.' }} />
                <PasswordControl
                    id="demo-form-password"
                    name="password"
                    label="Create a password"
                    required
                    minLength={10}
                    rules={[rule]}
                    problems={{ valueMissing: 'Fill this in.', tooShort: rule.label }}
                    words={{ show: 'Show password', rules: 'Password requirements', met: 'Done:', unmet: 'Not yet:' }}
                />
                <ChoiceControl id="demo-form-gender" name="gender" label="Gender" none="Not set" placeholder="Not set" choices={[{ value: '1', label: 'Man' }, { value: '2', label: 'Woman' }]} />
                <DateControl id="demo-form-birthday" name="birthday" label="Birthday" min="1900-01-01" max="2036-12-31" words={{ open: 'Choose a date', previous: 'Previous month', next: 'Next month', month: 'Month', year: 'Year' }} />
                <div class="actions start">
                    <button type="submit" class="button primary">
                        Check
                    </button>
                </div>
            </form>
        </Specimen>
    );
}

const SIZES: { size?: Size; title: string; height: string }[] = [
    { size: 'mini', title: 'Mini', height: '28 px (24 compact)' },
    { size: 'small', title: 'Small', height: '36 px (32 compact)' },
    { title: 'Regular', height: '52 px (48 compact)' },
];

/** Every field of one size is one height: a native input and select, and the UI SDK's select, date and password, in a row that would stretch them. */
function FieldSizesDemo(): JSX.Element {
    const words = { open: 'Choose a date', previous: 'Previous month', next: 'Next month', month: 'Month', year: 'Year' };
    return (
        <Specimen
            id="inputs-sizes"
            title="Field heights: one per size"
            description="A one-line field is its size's height (--field-size in controls.css), whatever holds it, so a grid or flex row doesn't stretch a select past the input beside it. Switch Compact density to see each size step down 4 px together."
            source="ui/controls.css"
            tags={['input', 'select', 'date-picker', 'password', 'size', 'height', 'compact', 'density']}
        >
            <div class="ui-size-rows">
                {SIZES.map((s) => (
                    <section class="ui-size-row" data-size={s.size ?? 'regular'}>
                        <h3>
                            {s.title} <span class="muted small">{s.height}</span>
                        </h3>
                        <div class="ui-size-fields">
                            <input class={s.size ? `ui-input ${s.size}` : 'ui-input'} aria-label={`${s.title} input`} placeholder="Input" />
                            <select class={s.size ? `ui-input ${s.size}` : 'ui-input'} aria-label={`${s.title} native select`}>
                                <option>Native select</option>
                            </select>
                            <ChoiceControl id={`size-choice-${s.title}`} name="choice" label="SDK select" size={s.size} placeholder="Choose" choices={[{ value: '1', label: 'One' }, { value: '2', label: 'Two' }]} />
                            <DateControl id={`size-date-${s.title}`} name="date" label="Date" size={s.size} words={words} />
                            <PasswordControl id={`size-password-${s.title}`} name="password" label="Password" size={s.size} placeholder="Password" words={{ show: 'Show password', rules: 'Rules', met: 'Done:', unmet: 'Not yet:' }} />
                        </div>
                    </section>
                ))}
            </div>
        </Specimen>
    );
}

const EDGES: { edge?: 'ink' | 'bottom' | 'hairline'; contrast?: true; title: string; chip: string; css: string; note: string }[] = [
    {
        title: 'Soft ring',
        chip: 'default',
        css: 'inset 0 0 0 1px var(--control-border-soft): #71717a at 20% in both schemes',
        note: 'The default in unacms/UNA#6692 (35f49f5e98): soft, about 1.3:1, as UNA’s and NEO’s fields were. The mix is a colour of its own (NEO’s --color-control-border-20), which iOS draws in a box-shadow.',
    },
    {
        contrast: true,
        title: 'More contrast',
        chip: 'Increase contrast',
        css: 'var(--control-border-more): #71717a at 80%; dark #71717a',
        note: 'With Increase contrast on (Display, or Settings → Account), or the device’s own setting unless it is off here: 3.3:1 on white, 3.1:1 on #27272a (WCAG 1.4.11). #6689’s default before #6692.',
    },
    {
        edge: 'bottom',
        title: 'Bottom edge + hairline',
        chip: 'before',
        css: 'inset 0 -1px 0 0 #71717a, inset 0 0 0 1px rgb(0 0 0 / .1)',
        note: '#6689 at b11105f6d4: 3:1 only along the bottom.',
    },
    {
        edge: 'ink',
        title: 'Ink ring',
        chip: 'before',
        css: 'inset 0 0 0 1px rgb(10 10 12 / .5); dark: rgb(250 250 250 / .38)',
        note: '#6689’s first take: 3.7:1 and 3.3:1.',
    },
    {
        edge: 'hairline',
        title: 'Hairline alone',
        chip: 'before',
        css: 'inset 0 0 0 1px rgb(0 0 0 / .1); dark: rgb(255 255 255 / .05)',
        note: 'UNA master’s sign-in field and NEO’s 1px border: 1.25:1, under WCAG 1.4.11’s 3:1.',
    },
];

/** The field edge una-rs draws, and the two it was chosen over, side by side (tokens.css --field-edge, data-field-edge). */
function FieldEdgeDemo(): JSX.Element {
    return (
        <Specimen
            id="inputs-edge"
            title="Field edge: the default, more contrast, and the takes before it"
            description="All are box-shadows over a transparent 1px border, so nothing moves on focus and iOS keeps smooth corners. Focus is the same in each: a full accent ring with a 3px halo at 25%; invalid draws it in the danger colour. Tab into a field to compare."
            source="styles/tokens.css"
            tags={['input', 'edge', 'ring', 'hairline', 'wcag', '#6689']}
        >
            <div class="ui-compare">
                {EDGES.map((e, i) => (
                    <div class="ui-compare-col" data-field-edge={e.edge} data-contrast={e.contrast ? 'more' : undefined}>
                        <div class="ui-compare-col-head">
                            <h3>{e.title}</h3>
                            <span class={i === 0 ? 'chip accent' : 'chip'}>{e.chip}</span>
                        </div>
                        <div class="ui-field-col">
                            <label for={`edge-${i}`}>Email</label>
                            <input id={`edge-${i}`} class="ui-input" type="email" placeholder="name@example.com" />
                        </div>
                        <input class="ui-input" aria-label="Invalid example" aria-invalid="true" value="not-an-email" />
                        <p class="ui-compare-note"><code>{e.css}</code></p>
                        <p class="ui-compare-note">{e.note}</p>
                    </div>
                ))}
            </div>
        </Specimen>
    );
}

export const INPUT_SPECIMENS: SpecimenMeta[] = [
    {
        id: 'inputs-edge',
        section: 'inputs',
        title: 'Field edge: the default, more contrast, and the takes before it',
        description: 'A soft control-border ring by default (20%), the 3:1 ring with Increase contrast (unacms/UNA#6692), and the bottom edge, ink ring and hairline before them.',
        source: 'styles/tokens.css',
        tags: ['input', 'edge', 'ring', 'hairline', 'border', 'wcag', 'contrast', 'accessibility', 'decision'],
        render: () => <FieldEdgeDemo />,
    },
    {
        id: 'inputs-native',
        section: 'inputs',
        title: 'Native fields (ui-input, select, textarea, checkbox, radio)',
        description: 'Plain semantic HTML inputs styled by controls.css with zero extra JS.',
        source: 'controls.css',
        tags: ['input', 'ui-input', 'select', 'textarea', 'checkbox', 'radio', 'validation'],
        render: () => <NativeInputsDemo />,
    },
    {
        id: 'inputs-sdk',
        section: 'inputs',
        title: '@ui-sdk/solid inputs and pickers',
        description: 'AsyncCombobox (live search), SelectField, SwitchField, SegmentedControl, InputGroup and OTPInput.',
        source: '@ui-sdk/solid/*',
        tags: ['combobox', 'select', 'switch', 'otp', '2fa', 'segmented', 'input-group'],
        render: () => <SdkPickersDemo />,
    },
    {
        id: 'inputs-sizes',
        section: 'inputs',
        title: 'Field heights: one per size',
        description: 'Input, native select, SDK select, date and password side by side at mini, small and regular: each size is one height, in standard and compact density.',
        source: 'ui/controls.css',
        tags: ['input', 'select', 'date-picker', 'password', 'size', 'height', 'compact', 'density'],
        render: () => <FieldSizesDemo />,
    },
    {
        id: 'inputs-form',
        section: 'inputs',
        title: 'Form fields on UI SDK',
        description: 'TextControl, PasswordControl (rules checked as typed), ChoiceControl (the app’s select) and DateControl (typed or picked).',
        source: 'ui/form-controls.tsx',
        tags: ['form', 'field', 'password', 'date-picker', 'calendar', 'select', 'validation', 'placeholder'],
        render: () => <FormFieldsDemo />,
    },
];
