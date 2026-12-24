/**
 * Display settings in a popover, for Studio's bar (Studio has no footer): light, dark or the system's, the density,
 * Increase contrast and Reduce motion (frame/access.tsx), and the language. The site's pages have the same choices
 * in the footer and the account menu (frame/display-tools.tsx). Loaded on intent, with UI SDK's popover.
 */
import { For, lazy, Loading } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Popover } from '../ui/popover';
import { patient } from '../app/chunks';
import { catalog, languages, t } from '../app/i18n';
import { setTheme, theme, type Theme } from '../app/theme';
import { changeLanguage } from './display-tools';

// Its own chunk, loaded from here and from Settings, so the first load names neither.
const AccessChoices = lazy(patient(() => import('./access').then((m) => ({ default: m.AccessChoices }))));

const THEMES: Theme[] = ['system', 'light', 'dark'];

export function Display(props: { trigger: JSX.Element; opened: boolean; label?: string; triggerClass?: string; side?: 'bottom' | 'top'; align?: 'start' | 'end' }): JSX.Element {
    const language = () => (
        <label class="ui-field">
            <span class="ui-label">{t('web.display.language')}</span>
            <select class="ui-input" data-ui="language" onChange={(e) => void changeLanguage(e.currentTarget.value)}>
                <For each={languages()?.languages ?? []}>
                    {(l) => (
                        <option value={l.locale} selected={catalog()?.locale === l.locale}>
                            {l.title}
                        </option>
                    )}
                </For>
            </select>
        </label>
    );
    return (
        <Popover trigger={props.trigger} label={t('web.display.title')} title={t('web.display.title')} openOnMount={props.opened} triggerClass={props.triggerClass ?? 'button ghost icon'} side={props.side} align={props.align}>
            <fieldset class="choices">
                <legend>{t('web.display.theme')}</legend>
                <For each={THEMES}>
                    {(value) => (
                        <label class="choice">
                            <input type="radio" name="theme" value={value} checked={theme() === value} onChange={() => setTheme(value)} />
                            {t(`web.display.theme.${value}`)}
                        </label>
                    )}
                </For>
            </fieldset>
            <Loading>
                <AccessChoices name="display" />
            </Loading>
            {language()}
        </Popover>
    );
}
