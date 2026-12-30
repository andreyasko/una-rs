/**
 * A form's fields on UI SDK, each a `Field` with its label, description and
 * errors, so the field states its rules, checks them as it is typed in, and
 * is one control to an agent (`agent.snapshot()`, a password redacted):
 *
 * - `TextControl`: one line, of a native input type.
 * - `PasswordControl`: hidden text with a show toggle and its rules listed
 *   under it, each checked as the password is typed.
 * - `ChoiceControl`: one of a list, as a select whose popup is the app's;
 *   `ChoiceSelect` is its select alone, for a field that draws its own label.
 * - `DateControl`: a date typed in the reader's format or picked in a
 *   calendar, submitted as an ISO date.
 *
 * Every one submits under its `name` with the form, as a native control
 * does. `error` is the server's word on the field: it shows at once, and
 * the caller clears it once the field is edited. The browser's own checks
 * (required, too short, not an email) show after a submit tries and then
 * follow the value; their words come in `problems`, as the wrappers don't
 * read the catalog. Words for the controls' buttons come in `words`.
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { CalendarDay, CalendarGrid, CalendarHeading, CalendarMonthSelect, CalendarNext, CalendarPrevious, CalendarWeekday, CalendarWeekdays, CalendarWeeks, CalendarYearSelect } from '@ui-sdk/solid/calendar';
import { DatePicker, DatePickerContent, DatePickerHint, DatePickerInput, DatePickerTrigger } from '@ui-sdk/solid/date-picker';
import { Field, FieldDescription, FieldError, FieldLabel } from '@ui-sdk/solid/field';
import { Input } from '@ui-sdk/solid/input';
import { PasswordInput, PasswordInputControl, PasswordInputToggle } from '@ui-sdk/solid/password-input';
import { Select, SelectContent, SelectGroup, SelectGroupLabel, SelectItem, SelectItemIndicator, SelectTrigger, SelectValue } from '@ui-sdk/solid/select';
import { Glyph } from './glyphs';
import { ScrollBar } from './scrollbar';
import './ui.css';

/** The browser's checks a field can fail, and the words each gets. */
export type Problems = Partial<Record<'valueMissing' | 'typeMismatch' | 'tooShort' | 'tooLong' | 'badInput' | 'rangeUnderflow' | 'rangeOverflow' | 'patternMismatch', string>>;

type Common = {
    /** The control's id; its label, description and errors take theirs from the field. */
    id: string;
    name: string;
    label: string;
    help?: string | null;
    required?: boolean;
    /** The server's problem with the value, said until the field is edited. */
    error?: string | null;
    problems?: Problems;
    /** Runs as the value changes, by typing, a choice, or an agent. */
    onEdit?: () => void;
    /** `data-ui` of the field. */
    ui?: string;
    /** The size, as `.ui-input`'s (controls.css): every control of one size is one height. */
    size?: Size;
};

export type Size = 'mini' | 'small' | 'large';

/** The field's classes with its size. */
const sized = (base: string, size?: Size) => (size ? `${base} ${size}` : base);
/** A button inside a field: a step smaller than the field. */
const inner = (size?: Size) => (size === 'small' || size === 'mini' ? 'button ghost icon mini' : 'button ghost icon small');

function Errors(props: { error?: string | null; problems?: Problems }): JSX.Element {
    return (
        <>
            <FieldError class="field-error" data-ui="field-error" match={!!props.error}>
                {props.error}
            </FieldError>
            <For each={Object.entries(props.problems ?? {})}>
                {([key, words]) => (
                    <FieldError class="field-error" data-ui="field-error" match={!props.error && (key as keyof Problems)}>
                        {words}
                    </FieldError>
                )}
            </For>
        </>
    );
}

const Help = (props: { help?: string | null }) => (
    <Show when={props.help}>
        <FieldDescription class="muted small">{props.help}</FieldDescription>
    </Show>
);

export function TextControl(
    props: Common & {
        type?: 'text' | 'email' | 'number' | 'url' | 'tel';
        autocomplete?: string;
        placeholder?: string | null;
        /** Set once, as the control is made. */
        initial?: string;
        step?: string;
        maxLength?: number;
    },
): JSX.Element {
    return (
        <Field class="ui-field" invalid={props.error ? true : undefined} data-ui={props.ui}>
            <FieldLabel class="ui-label">{props.label}</FieldLabel>
            <Input
                class={sized('ui-input', props.size)}
                id={props.id}
                name={props.name}
                type={props.type ?? 'text'}
                step={props.step}
                maxlength={props.maxLength}
                autocomplete={props.autocomplete}
                placeholder={props.placeholder ?? undefined}
                required={props.required}
                defaultValue={props.initial}
                onValueChange={() => props.onEdit?.()}
            />
            <Help help={props.help} />
            <Errors error={props.error} problems={props.problems} />
        </Field>
    );
}

export type Rule = { label: string; test: (value: string) => boolean };

/**
 * A new password, or the current one (`autocomplete="current-password"`, no rules). The rules are listed from the
 * start, each with Lucide's info until the password meets it and its circle-check after; once a submit has tried, the
 * ones it doesn't meet turn the danger colour. `minLength`/`maxLength` are the browser's own check of the same rules, which holds the submit back.
 */
export function PasswordControl(
    props: Common & {
        autocomplete?: 'new-password' | 'current-password';
        placeholder?: string | null;
        minLength?: number;
        maxLength?: number;
        rules?: Rule[];
        words: { show: string; rules: string; met: string; unmet: string };
    },
): JSX.Element {
    const [value, setValue] = createSignal('');
    const [tried, setTried] = createSignal(false);
    const state = (rule: Rule) => (rule.test(value()) ? 'met' : tried() || props.error ? 'unmet' : 'todo');
    return (
        <Field class="ui-field" invalid={props.error ? true : undefined} data-ui={props.ui ?? 'password-field'} data-agent-secret="">
            <FieldLabel class="ui-label">{props.label}</FieldLabel>
            <PasswordInput
                class={sized('ui-input ui-password', props.size)}
                name={props.name}
                required={props.required}
                autoComplete={props.autocomplete ?? 'new-password'}
                onValueChange={(v) => {
                    setValue(v);
                    props.onEdit?.();
                }}
            >
                <PasswordInputControl
                    class="ui-password-field"
                    id={props.id}
                    placeholder={props.placeholder ?? undefined}
                    minlength={props.minLength}
                    maxlength={props.maxLength}
                    onInvalid={() => void setTried(true)}
                />
                <PasswordInputToggle class={inner(props.size)} data-ui="password-toggle" aria-label={props.words.show}>
                    {(s: { visible: boolean }) => <Glyph name={s.visible ? 'eye-off' : 'eye'} />}
                </PasswordInputToggle>
            </PasswordInput>
            <Help help={props.help} />
            <Show when={props.rules?.length}>
                <FieldDescription class="ui-rules" data-ui="password-rules" aria-label={props.words.rules} render={(p: object) => <ul {...(p as JSX.HTMLAttributes<HTMLUListElement>)} />}>
                    <For each={props.rules}>
                        {(rule) => (
                            <li class="ui-rule" data-state={state(rule)}>
                                <Glyph name={state(rule) === 'met' ? 'circle-check' : 'info'} size={16} />
                                <span class="visually-hidden">{state(rule) === 'met' ? props.words.met : props.words.unmet}</span>
                                <span>{rule.label}</span>
                            </li>
                        )}
                    </For>
                </FieldDescription>
            </Show>
            {/* The rules above say what is wrong; these are for screen readers, which hear errors and not the list. */}
            <FieldError class="field-error" data-ui="field-error" match={!!props.error}>
                {props.error}
            </FieldError>
            <For each={Object.entries(props.problems ?? {})}>
                {([key, words]) => (
                    <FieldError class={key === 'tooShort' || key === 'tooLong' ? 'visually-hidden' : 'field-error'} data-ui="field-error" match={!props.error && (key as keyof Problems)}>
                        {words}
                    </FieldError>
                )}
            </For>
        </Field>
    );
}

/** `group` names the heading the choice is listed under, as an `<optgroup>`'s label; choices of one group come together. */
export type Choice = { value: string; label: string; group?: string };

/**
 * What picks one of a list, wherever it is drawn: `value` with `onChange` follows the caller's state (a pick the
 * caller doesn't take, as when a save fails or a navigation is held, leaves the old choice showing); without it,
 * `initial` is the choice the control starts with. Where none is required, the first item takes the choice back
 * (`none`, valued `''`).
 */
export type Choosing = {
    choices: Choice[];
    name?: string;
    required?: boolean;
    placeholder?: string;
    none?: string;
    initial?: string;
    value?: string;
    onChange?: (value: string) => void;
    onEdit?: () => void;
    disabled?: boolean;
    /** Said while what the pick started is saved. */
    busy?: boolean;
    size?: Size;
};

const Option = (props: { choice: Choice }) => (
    <SelectItem class="ui-option" value={props.choice.value} data-value={props.choice.value}>
        <span>{props.choice.label}</span>
        <SelectItemIndicator class="ui-select-check">
            <Glyph name="check" size={16} />
        </SelectItemIndicator>
    </SelectItem>
);

/** The choices in runs of one group each, in the order the groups first come. */
function sections(choices: Choice[]): { group?: string; choices: Choice[] }[] {
    const out: { group?: string; choices: Choice[] }[] = [];
    for (const c of choices) {
        const run = out.find((s) => s.group === c.group);
        if (run) run.choices.push(c);
        else out.push({ group: c.group, choices: [c] });
    }
    return out;
}

/**
 * The select alone: its trigger and popup, for a field that draws its own label, help and errors (`aria` names them
 * on the trigger, as on a native control).
 */
export function ChoiceSelect(props: Choosing & { id?: string; aria?: Record<string, string | undefined> }): JSX.Element {
    const items = () => (props.required || props.none == null ? props.choices : [{ value: '', label: props.none }, ...props.choices]);
    return (
        <Select
            items={items()}
            name={props.name}
            required={props.required}
            disabled={props.disabled}
            placeholder={props.placeholder ?? ''}
            defaultValue={props.initial}
            // `''` with no item of that value is nothing chosen: the placeholder shows, as at the start.
            value={props.value === '' && !items().some((c) => c.value === '') ? null : props.value}
            onValueChange={(v: string | null) => {
                props.onChange?.(v ?? '');
                props.onEdit?.();
            }}
        >
            <SelectTrigger class={sized('ui-input ui-select-field', props.size)} id={props.id} data-ui="select-trigger" aria-busy={props.busy ? 'true' : undefined} {...(props.aria ?? {})}>
                <SelectValue class="ui-select-value" />
                <Glyph name="chevron-down" size={props.size === 'small' || props.size === 'mini' ? 16 : undefined} />
            </SelectTrigger>
            <SelectContent class={props.size === 'small' || props.size === 'mini' ? 'ui-popup ui-select-popup fit' : 'ui-popup ui-select-popup'} data-ui="select-popup" sideOffset={6}>
                <For each={sections(items())}>
                    {(section) =>
                        section.group == null ? (
                            <For each={section.choices}>{(c) => <Option choice={c} />}</For>
                        ) : (
                            <SelectGroup class="ui-select-group">
                                <SelectGroupLabel class="ui-menu-label">{section.group}</SelectGroupLabel>
                                <For each={section.choices}>{(c) => <Option choice={c} />}</For>
                            </SelectGroup>
                        )
                    }
                </For>
                <ScrollBar />
            </SelectContent>
        </Select>
    );
}

/** How a field lays out: `inline` puts the label and the control on one line, as a settings row does. */
type Layout = {
    /** Classes added to the field's own (`grow`, a page's). */
    class?: string;
    /** The label is read, not shown: what it names is plain from where the field is. */
    hideLabel?: boolean;
    inline?: boolean;
};

const fieldClass = (l: Layout) => ['ui-field', l.inline ? 'ui-field-inline' : '', l.class ?? ''].filter(Boolean).join(' ');

/** One of a list, as a select whose popup is the app's. */
export function ChoiceControl(props: Omit<Common, 'onEdit' | 'name'> & Choosing & Layout): JSX.Element {
    return (
        <Field class={fieldClass(props)} invalid={props.error ? true : undefined} data-ui={props.ui ?? 'choice-field'}>
            <FieldLabel class={props.hideLabel ? 'visually-hidden' : 'ui-label'}>{props.label}</FieldLabel>
            <ChoiceSelect {...props} />
            <Help help={props.help} />
            <Errors error={props.error} problems={props.problems} />
        </Field>
    );
}

/** A date, typed or picked; `max` and `min` are ISO dates. */
export function DateControl(
    props: Omit<Common, 'name'> & { name?: string } &
        Layout & {
        locale?: string;
        min?: string;
        max?: string;
        initial?: string;
        /** The caller's date, an ISO date or `''`; with `onChange`, as `ChoiceControl`'s `value`. */
        value?: string;
        /** A whole date as it is typed or picked, or `''` once the field is emptied. */
        onChange?: (value: string) => void;
        words: { open: string; previous: string; next: string; month: string; year: string };
    },
): JSX.Element {
    return (
        <Field class={fieldClass(props)} invalid={props.error ? true : undefined} data-ui={props.ui ?? 'date-field'}>
            <FieldLabel class={props.hideLabel ? 'visually-hidden' : 'ui-label'}>{props.label}</FieldLabel>
            <DatePicker
                class="ui-date-picker"
                name={props.name}
                required={props.required}
                locale={props.locale}
                min={props.min}
                max={props.max}
                defaultValue={props.initial}
                value={props.value === undefined ? undefined : props.value || null}
                onValueChange={(v) => {
                    props.onChange?.(typeof v === 'string' ? v : '');
                    props.onEdit?.();
                }}
            >
                <div class="ui-date">
                    <DatePickerInput class={sized('ui-input ui-date-field', props.size)} id={props.id} />
                    <DatePickerTrigger class={`${inner(props.size)} ui-date-trigger`} data-ui="date-trigger" aria-label={props.words.open}>
                        <Glyph name="calendar" />
                    </DatePickerTrigger>
                </div>
                {/* The format the date is typed in, in the reader's language. */}
                <DatePickerHint class="muted small" data-ui="date-hint" />
                <DatePickerContent class="ui-popup ui-calendar" data-ui="date-popup">
                    <div class="ui-calendar-head">
                        <CalendarPrevious class="button ghost icon small" aria-label={props.words.previous}>
                            <Glyph name="chevron-left" />
                        </CalendarPrevious>
                        <CalendarHeading class="visually-hidden" />
                        <CalendarMonthSelect class="ui-input small" aria-label={props.words.month} />
                        <CalendarYearSelect class="ui-input small" aria-label={props.words.year} />
                        <CalendarNext class="button ghost icon small" aria-label={props.words.next}>
                            <Glyph name="chevron-right" />
                        </CalendarNext>
                    </div>
                    <CalendarGrid class="ui-calendar-grid">
                        <CalendarWeekdays>{(index) => <CalendarWeekday class="ui-weekday" index={index} />}</CalendarWeekdays>
                        <CalendarWeeks>{(cell) => <CalendarDay class="ui-day" value={cell.date} />}</CalendarWeeks>
                    </CalendarGrid>
                </DatePickerContent>
            </DatePicker>
            <Help help={props.help} />
            <Errors error={props.error} problems={props.problems} />
        </Field>
    );
}
