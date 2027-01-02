/**
 * The tabs a person or an organization adds to their page, and a group's admins to the group's (docs/list-navigation.md,
 * "Tabs on a profile's page"), as their header has them: links everyone sees, with "+" and a menu on each (right-click,
 * a long press, Shift+F10) for those who may change them. The dialog and the menu are a chunk of their own (tab-menus.tsx).
 */
import { createEffect, createSignal, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { t } from '../app/i18n';
import type { Subject } from '../blocks/subject';
import { OnIntent } from '../frame/intent';

export type ProfileTab = Schemas['ProfileTab'];

/** A page's added tabs, and what changing them needs. */
export type PageTabs = {
    /** Whose they are: the profile's id, or the group's. */
    id: string;
    /** The page they are on, `/people/12`. */
    page: string;
    items: () => ProfileTab[];
    may: () => boolean;
    /** Whether they may add one or change what one says, when that is less than `may`: a suspended owner only takes tabs away and orders them. */
    mayWrite?: () => boolean;
    /** The page as it is now, asked for again after a change; settles once it is drawn. */
    changed: () => Promise<void>;
};

const PlusIcon = () => (
    <svg class="icon" viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
        <path d="M12 5v14M5 12h14" />
    </svg>
);

const menus = () => import('./tab-menus');
type Menus = Awaited<ReturnType<typeof menus>>;
const [loaded, setLoaded] = createSignal<Menus | null>(null);
let asked = false;
/** The menus' code, once the page is idle, for one who may change tabs that are there. */
function whenIdle(want: () => boolean) {
    createEffect(want, (wanted) => {
        if (!wanted || asked) return;
        asked = true;
        const load = () => void menus().then((m) => setLoaded(() => m), () => (asked = false));
        if (typeof requestIdleCallback === 'function') requestIdleCallback(load, { timeout: 3000 });
        else setTimeout(load, 500);
    });
}

/** What the header draws of them, besides the links themselves (blocks/subject.tsx, `addedTabs`). */
export function changing(tabs: PageTabs): Pick<Subject, 'tab' | 'end'> {
    whenIdle(() => tabs.may() && tabs.items().length > 0);
    return {
        tab: (tab, plain, render) => (
            <Show when={tabs.may() && tabs.items().some((i) => i.id === tab().id) ? loaded() : null} fallback={plain}>
                {(m) => {
                    const Tab = m().TabMenu;
                    return <Tab tabs={tabs} id={tab().id} render={render} />;
                }}
            </Show>
        ),
        end: (size) => {
            const name = () => t('web.profile.tab.add');
            return (
                <Show when={tabs.may() && (tabs.mayWrite?.() ?? true)}>
                    <OnIntent
                        load={menus}
                        button={(on) => (
                            <button type="button" class={`button ${size()} ghost icon list-views-add`} aria-label={name()} title={name()} data-ui="profile-tab-add" aria-haspopup="dialog" {...on}>
                                <PlusIcon />
                            </button>
                        )}
                    >
                        {(m) => <m.AddTab tabs={tabs} label={name()} size={size()} icon={<PlusIcon />} />}
                    </OnIntent>
                </Show>
            );
        },
    };
}
