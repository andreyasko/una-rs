/**
 * A settings group's words, as Configuration shows them and the command
 * palette finds them: its title (`settings.<key>`) and each field's label
 * and help (`form.<key>.<field>`), from the catalog, else the key made
 * readable.
 */
import type { SettingsGroupInfo } from '../app/api';
import { has, t } from '../app/i18n';
import { humanize } from './load';
import type { JsonSchema } from './schema-form';

export const titleOf = (g: SettingsGroupInfo) => (has(`settings.${g.key}`) ? t(`settings.${g.key}`) : humanize(g.key));
export const aboutOf = (g: SettingsGroupInfo) => (has(`settings.${g.key}.about`) ? t(`settings.${g.key}.about`) : '');

/** Every field's words in a group, for the searches: label and help, by path. */
export function fieldsOf(g: SettingsGroupInfo): { path: string; label: string; help: string }[] {
    const out: { path: string; label: string; help: string }[] = [];
    const props = ((g.schema ?? {}) as JsonSchema).properties ?? {};
    for (const name of Object.keys(props)) {
        const key = `form.${g.key}.${name}`;
        out.push({ path: name, label: has(key) ? t(key) : humanize(name), help: has(`${key}.help`) ? t(`${key}.help`) : '' });
    }
    return out;
}
