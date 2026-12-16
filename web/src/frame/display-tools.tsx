/**
 * The display tools, as UNA's footer has them (`switch_language`, `color_scheme`, `accessibility`) and NEO's
 * MenuFooter: the language, the theme, and the accessibility choices (Increase contrast, Reduce motion and Compact
 * mode, frame/access.tsx), each a menu of its own. The footer opens them from its buttons (`ToolMenu`); the account
 * menu's foot holds the same three as submenus (`AccountTools`), as UNA's account popup repeats its footer. A
 * member's language is their account's (`PATCH /me`); a guest's is kept in this browser. Loaded on intent, with UI
 * SDK's menu.
 */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { contrast, motion, setContrast, setMotion, type Contrast, type Motion } from '../app/access';
import { applyLocale, catalog, languages, t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { send } from '../app/send';
import { loadMe, me } from '../app/session';
import { density, setDensity, setTheme, theme, withoutTransitions, type Theme } from '../app/theme';
import { Menu, SubMenu, type MenuEntry } from '../ui/menu';
import { AccessIcon, GlobeIcon, ThemeIcon } from './display-icons';

export type Tool = 'language' | 'theme' | 'access';

const THEMES: Theme[] = ['system', 'light', 'dark'];
const CONTRASTS: [Contrast, string][] = [['system', 'web.display.system'], ['more', 'web.display.on'], ['less', 'web.display.off']];
const MOTIONS: [Motion, string][] = [['system', 'web.display.system'], ['reduce', 'web.display.on']];

/** The language for this account, or this browser for a guest. */
export async function changeLanguage(locale: string): Promise<void> {
    try {
        if (me()) {
            await send('PATCH', '/me', { locale });
            await loadMe();
        }
        await applyLocale(locale);
    } catch (e) {
        notify({ title: problemText(e), kind: 'error' });
    }
}

/** Whether the site serves two or more languages, so there is one to choose. */
export const choosesLanguage = () => (languages()?.languages.length ?? 0) > 1;

function entries(tool: Tool): MenuEntry[] {
    if (tool === 'language') {
        const options = (languages()?.languages ?? []).map((l) => ({ value: l.locale, label: l.title }));
        return [{ kind: 'choice', name: 'language', label: t('web.display.language'), value: catalog()?.locale ?? '', options, close: true }];
    }
    if (tool === 'theme') {
        const options = THEMES.map((value) => ({ value, label: t(`web.display.theme.${value}`) }));
        return [{ kind: 'choice', name: 'theme', label: t('web.display.theme'), value: theme(), options, close: true }];
    }
    return [
        { kind: 'choice', name: 'contrast', label: t('web.display.contrast'), value: contrast(), options: CONTRASTS.map(([value, key]) => ({ value, label: t(key) })) },
        { kind: 'choice', name: 'motion', label: t('web.display.motion'), value: motion(), options: MOTIONS.map(([value, key]) => ({ value, label: t(key) })) },
        { kind: 'separator' },
        { kind: 'check', name: 'density', label: t('web.display.compact_mode'), checked: density() === 'compact' },
    ];
}

function choose(name: string, value: string) {
    if (name === 'language') void changeLanguage(value);
    else if (name === 'theme') withoutTransitions(() => setTheme(value as Theme));
    else if (name === 'contrast') setContrast(value as Contrast);
    else if (name === 'motion') setMotion(value as Motion);
}

const check = (name: string, on: boolean) => name === 'density' && setDensity(on ? 'compact' : 'standard');

/** A tool's menu from the footer's button, opened as it loads (the button was pressed, `opened`). */
export function ToolMenu(props: { tool: Tool; trigger: JSX.Element; label: string; triggerClass?: string; opened?: 'first' | 'last' }): JSX.Element {
    return (
        <Menu
            trigger={props.trigger}
            label={props.label}
            triggerClass={props.triggerClass ?? 'button ghost icon small'}
            entries={entries(props.tool)}
            onChoice={choose}
            onCheck={check}
            openOnMount={props.opened}
            pendingLabel={t('web.pending')}
            side="top"
            align="end"
        />
    );
}

/** The three as submenus, in the account menu's foot (frame/account-menu.tsx). */
export function AccountTools(props: { close: () => void }): JSX.Element {
    const tool = (name: Tool, face: JSX.Element, label: string) => (
        <SubMenu trigger={face} label={label} triggerClass="button ghost icon mini" ui={`account-${name}`} entries={entries(name)} close={props.close} onChoice={choose} onCheck={check} />
    );
    return (
        <>
            <Show when={choosesLanguage()}>{tool('language', <GlobeIcon />, t('web.display.language'))}</Show>
            {tool('theme', <ThemeIcon />, t('web.display.theme'))}
            {tool('access', <AccessIcon />, t('web.display.accessibility'))}
        </>
    );
}
