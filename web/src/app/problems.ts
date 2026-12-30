/**
 * A problem in words, by its `code`: `problem.<code>` from the catalog,
 * which modules word for the problems people meet, else the app's own line
 * for nothing answering (`web.problem.network`), else a general one that
 * names the code so a report can quote it. The server's `title` and
 * `detail` are English for developers and never shown.
 */
import { Problem } from './api';
import { has, t } from './i18n';

export function problemText(e: unknown): string {
    if (!(e instanceof Problem)) return t('web.problem.unknown', { code: 'client' });
    if (e.dismissed) return '';
    if (has(`problem.${e.code}`)) return t(`problem.${e.code}`);
    if (has(`web.problem.${e.code}`)) return t(`web.problem.${e.code}`);
    return t('web.problem.unknown', { code: e.code });
}

/** The words for a field's own error, by its code; null when there's none to show. */
export function fieldText(e: unknown, field: string): string | null {
    if (!(e instanceof Problem)) return null;
    const error = e.errors.find((x) => x.field === field);
    if (!error) return null;
    const key = [`problem.${error.code}`, `web.problem.${error.code}`].find(has);
    return key ? t(key) : t('web.problem.field', { code: error.code });
}
