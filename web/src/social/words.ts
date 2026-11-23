/**
 * A refusal in words, for the member's forms. A problem's own code is
 * worded by app/problems.ts; a field's error by its code, from the modules'
 * catalogs (`problem.<code>`) or, for the codes they don't word, the app's
 * own (`web.problem.<code>`), else a line that names the code.
 */
import { Problem } from '../app/api';
import { has, t } from '../app/i18n';
import { problemText } from '../app/problems';

const worded = (code: string) => (has(`problem.${code}`) ? t(`problem.${code}`) : has(`web.problem.${code}`) ? t(`web.problem.${code}`) : t('web.problem.field', { code }));

/** The words for the error una-rs gave one of `fields` (a path such as `poll.options`, or its start); null when it gave none. */
export function fieldWords(e: unknown, ...fields: string[]): string | null {
    if (!(e instanceof Problem)) return null;
    const error = e.errors.find((x) => fields.some((f) => x.field === f || x.field.startsWith(`${f}.`) || x.field.startsWith(`${f}[`)));
    return error ? worded(error.code) : null;
}

/** The words for a refusal with no field of the form to show it at: its field errors' words if it has any, else the problem's. */
export function refusalWords(e: unknown, ...shownFields: string[]): string {
    if (e instanceof Problem && !e.dismissed) {
        const other = e.errors.filter((x) => !shownFields.some((f) => x.field === f || x.field.startsWith(`${f}.`) || x.field.startsWith(`${f}[`)));
        if (other.length) return other.map((x) => worded(x.code)).join(' ');
        if (e.errors.length) return '';
    }
    return problemText(e);
}
