/**
 * What a form holds that can't be read, asked before it is sent. The app's
 * forms are `novalidate`, since una-rs says what is wrong with a value, but
 * what a browser can't read never reaches it: a date half filled in or a
 * mistyped number is `''` in `FormData`, as an empty field is, and would be
 * left out, or erase the value that was there, without a word.
 */

type Held = { name: string; willValidate: boolean; validity: ValidityState } & Element;

/**
 * The names of the controls whose input can't be read; an empty required one isn't among them. The app's date control
 * (ui/form-controls.tsx, `DateControl`) keeps its text in a field with no name and says so with a validity of its
 * own; it is named by the hidden field it is sent with.
 */
export function unfinished(root: HTMLFormElement): string[] {
    const names = new Set<string>();
    for (const control of Array.from(root.elements) as Held[]) {
        if (!control.willValidate) continue;
        if (control.validity.badInput && control.name) names.add(control.name);
        else if (control.validity.customError && !control.name) {
            const sent = control.closest('.ui-date-picker')?.querySelector<HTMLInputElement>('input[type="hidden"][name]');
            if (sent) names.add(sent.name);
        }
    }
    return [...names];
}

/**
 * The fields that hold a form back, each with the code of why: `invalid` for input that can't be read, `half_range`
 * for a range with one end, which are two controls, `<field>.min` and `<field>.max`.
 */
export function unreadable<H extends { field: string; widget: string }>(root: HTMLFormElement, values: { get(name: string): unknown }, hints: readonly H[]): { hint: H; code: 'invalid' | 'half_range' }[] {
    const names = new Set(unfinished(root));
    return hints.flatMap((hint): { hint: H; code: 'invalid' | 'half_range' }[] => {
        const controls = hint.widget === 'range' ? [`${hint.field}.min`, `${hint.field}.max`] : [hint.field];
        if (controls.some((name) => names.has(name))) return [{ hint, code: 'invalid' }];
        const given = controls.filter((name) => String(values.get(name) ?? '').trim() !== '');
        return hint.widget === 'range' && given.length === 1 ? [{ hint, code: 'half_range' }] : [];
    });
}
