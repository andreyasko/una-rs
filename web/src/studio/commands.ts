/**
 * Studio in the command palette: the areas the viewer may open, from the
 * area list and what their routes name (areas.ts, access.ts), and the
 * settings by the words Configuration shows (words.ts), from `GET
 * /admin/settings` for those it answers. The palette loads this only for
 * viewers who may open Studio, through its own lazy import, which
 * scripts/check-build.mjs allows beside the gate's: nobody else downloads
 * any of it.
 */
import { get, type SettingsGroupInfo } from '../app/api';
import { t } from '../app/i18n';
import { me } from '../app/session';
import { may, opens } from './access';
import { AREAS, areaPath } from './areas';
import { fieldsOf, titleOf } from './words';

export type StudioCommand = { href: string; label: string; hint?: string; keywords?: string[]; field?: string };

/** The areas the viewer may open, in the rail's order. */
export function areaCommands(): StudioCommand[] {
    return AREAS.filter(opens).map((a) => ({ href: areaPath(a.slug), label: t(`web.studio.area.${a.slug}`), keywords: [t('menu.studio')] }));
}

/** Every settings group the viewer's parts open, and each of its fields, by their words. */
export async function settingsCommands(signal: AbortSignal): Promise<StudioCommand[]> {
    if (!may(me(), 'listSettings')) return [];
    const groups = await get<SettingsGroupInfo[]>('/admin/settings', signal);
    return groups.flatMap((g) => {
        const title = titleOf(g);
        const href = `/studio/settings/${g.key}`;
        return [
            { href, label: title, hint: t('web.studio.area.settings'), keywords: [g.key] },
            ...fieldsOf(g).map((f) => ({ href, label: f.label, hint: title, keywords: [f.path, f.help].filter(Boolean), field: `f-${g.key}-${f.path}` })),
        ];
    });
}

/** Focuses a settings field once its form is on the page; gives up after two seconds. */
export function focusField(id: string) {
    const until = Date.now() + 2000;
    const tick = () => {
        const el = document.getElementById(id);
        if (el) return el.focus();
        if (Date.now() < until) requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
}
