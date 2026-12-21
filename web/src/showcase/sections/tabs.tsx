/**
 * Tabs and segmented controls: which is which (docs/web-controls.md, "Tabs and segmented controls"), the two
 * looks tabs come in, and where each bar in the app stands.
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Segmented } from '../../ui/segmented';
import { Tabs, type Tab, type TabsVariant } from '../../ui/tabs';
import { Specimen, type SpecimenMeta } from '../specimen';

const ListIcon = () => (
    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
        <path d="M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01" />
    </svg>
);
const ImageIcon = () => (
    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <rect x="3" y="3" width="18" height="18" rx="2" />
        <circle cx="9" cy="9" r="2" />
        <path d="m21 15-3.1-3.1a2 2 0 0 0-2.8 0L6 21" />
    </svg>
);
const PeopleIcon = () => (
    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2M9 11a4 4 0 1 0 0-8 4 4 0 0 0 0 8M22 21v-2a4 4 0 0 0-3-3.9M16 3.1a4 4 0 0 1 0 7.8" />
    </svg>
);

const note = (text: string) => () => <p class="ui-compare-note">{text}</p>;

const PANELS: Tab[] = [
    { value: 'posts', label: 'Posts', icon: ListIcon, count: 12, panel: note('The posts panel. Left and Right move between the tabs, mirrored in right-to-left text; Tab goes into the panel.') },
    { value: 'photos', label: 'Photos', icon: ImageIcon, count: 48, panel: note('The photos panel: different content in the same place.') },
    { value: 'members', label: 'Members', icon: PeopleIcon, count: 7, panel: note('The members panel. The line or the capsule slides to the tab you chose.') },
];

const PLAIN: Tab[] = PANELS.map(({ icon: _icon, count: _count, ...rest }) => rest);

function TabsPair(props: { variant: TabsVariant }): JSX.Element {
    return (
        <div class="ui-compare">
            <div class="ui-compare-col">
                <h3>Regular</h3>
                <Tabs label={`${props.variant} tabs, regular`} variant={props.variant} tabs={PLAIN} />
            </div>
            <div class="ui-compare-col">
                <h3>Small, with icons and counts</h3>
                <Tabs label={`${props.variant} tabs, small`} variant={props.variant} size="sm" tabs={PANELS} />
            </div>
        </div>
    );
}

/** Tabs that are pages: links in a `<nav>`, the current one `aria-current="page"`, with no UI SDK on the page. */
function PageTabs(props: { variant: TabsVariant; size?: 'sm' }): JSX.Element {
    const sections = ['Timeline', 'About', 'Content', 'Followers'];
    const [current, setCurrent] = createSignal(sections[0]);
    return (
        <nav class="u-tabs" data-variant={props.variant} data-size={props.size} aria-label={`Sample ${props.variant} page tabs`} data-vt-nav data-vt-indicator={props.variant === 'capsule' ? 'chip' : 'line'}>
            <For each={sections}>
                {(name) => (
                    <a
                        class="u-tab"
                        href={`#${name.toLowerCase()}`}
                        aria-current={current() === name ? 'page' : undefined}
                        onClick={(e) => {
                            // In the app each link is its own page; here it only moves the mark.
                            e.preventDefault();
                            setCurrent(name);
                        }}
                    >
                        <span>{name}</span>
                    </a>
                )}
            </For>
        </nav>
    );
}

function WhichOne(): JSX.Element {
    const [sort, setSort] = createSignal('created');
    return (
        <Specimen
            id="tabs-or-segmented"
            title="Tabs or a segmented control"
            description="Ask what the choice changes. Different content (a section, a panel, a page) is tabs. The same content sorted, filtered or shown another way, or a setting, is a segmented control: one value, a radio group, a few options."
            source="@ui-sdk/solid/tabs + segmented-control"
            tags={['tabs', 'segmented', 'radio']}
        >
            <div class="ui-compare">
                <div class="ui-compare-col">
                    <h3>Tabs: each has its own content</h3>
                    <Tabs label="Group sections" variant="capsule" tabs={PLAIN} />
                </div>
                <div class="ui-compare-col">
                    <h3>Segmented: one value for the same list</h3>
                    <Segmented
                        label="Sort discussions by"
                        value={sort()}
                        onValueChange={(v) => setSort(v)}
                        options={[
                            { value: 'created', label: 'Created' },
                            { value: 'commented', label: 'Commented' },
                            { value: 'top', label: 'Top' },
                        ]}
                    />
                    <p class="ui-compare-note">
                        A track with a thumb that slides, never separate pills, so it can't be taken for capsule tabs. Screen readers hear a radio group; it can be part of a form.
                    </p>
                </div>
            </div>
        </Specimen>
    );
}

/** Where each bar in the app stands against the rule, and what it should become. */
const BARS: { bar: string; where: string; is: string; today: string; next: string }[] = [
    { bar: 'Studio tabs (settings, pages, roles, agents, jobs, modules, fields)', where: '/studio/…', is: 'Tabs, panels', today: 'Tabs, underline', next: 'Done' },
    { bar: 'Reactions by kind', where: 'who reacted to a post', is: 'Tabs, panels', today: 'Its own tablist (.reactors-tabs)', next: 'Tabs, small' },
    { bar: 'Component sections', where: '/ui', is: 'Tabs, pages', today: 'Links, underline', next: 'Done' },
    { bar: 'Page header sections', where: '/discussions', is: 'Tabs, pages', today: 'Links, underline by default (padded, Bounce), capsule where the page sets it', next: 'Done' },
    { bar: 'Profile sections', where: '/people/…', is: 'Tabs, pages', today: 'Own pills (.profile-sections)', next: 'Links, the default look' },
    { bar: 'Group sections', where: '/groups/…', is: 'Tabs, pages', today: 'Own underline (.group-sections)', next: 'Links, the default look' },
    { bar: 'Search kinds', where: '/search', is: 'Tabs, pages', today: 'Chips', next: 'Links, capsule' },
    { bar: 'A profile’s content kinds', where: '/people/…/content', is: 'Tabs, pages', today: 'Chips', next: 'Links, capsule, small' },
    { bar: 'Conversation details', where: 'messages', is: 'Tabs, pages', today: 'Chips', next: 'Links, capsule, small' },
    { bar: 'Groups: All or Mine', where: '/groups', is: 'Segmented (a filter)', today: 'Chips', next: 'Segmented' },
    { bar: 'Inbox filters', where: 'messages', is: 'Segmented (a filter)', today: 'Chips', next: 'Segmented' },
    { bar: 'Discussions: Created or Commented', where: '/discussions', is: 'Segmented (a sort)', today: 'Segmented', next: 'Done' },
    { bar: 'Feed: full or compact', where: 'the home feed', is: 'Segmented (a view)', today: 'Segmented', next: 'Done' },
];

function Bars(): JSX.Element {
    return (
        <Specimen
            id="tabs-in-the-app"
            title="Every tab bar in the app"
            description="Each bar against the rule: what it is, how it's drawn today, and what it becomes."
            source="web/src"
            tags={['inventory']}
        >
            <div class="table-scroll">
                <table class="table manage-table ui-inventory">
                    <thead>
                        <tr>
                            <th scope="col">Bar</th>
                            <th scope="col">Where</th>
                            <th scope="col">It is</th>
                            <th scope="col">Today</th>
                            <th scope="col">Next</th>
                        </tr>
                    </thead>
                    <tbody>
                        <For each={BARS}>
                            {(b) => (
                                <tr>
                                    <th scope="row">{b.bar}</th>
                                    <td>{b.where}</td>
                                    <td>{b.is}</td>
                                    <td>{b.today}</td>
                                    <td>{b.next}</td>
                                </tr>
                            )}
                        </For>
                    </tbody>
                </table>
            </div>
        </Specimen>
    );
}

type Lab = {
    variant: TabsVariant;
    motion: 'before' | 'glide' | 'spring' | 'bounce' | 'stretch' | 'fade';
    chrome: 'filled' | 'text';
    shape: 'capsule' | 'rounded';
    hover: 'none' | 'outside' | 'inside';
    orientation: 'horizontal' | 'vertical';
    size: 'lg' | 'md' | 'sm';
};

const GLIDE: Lab = { variant: 'capsule', motion: 'glide', chrome: 'filled', shape: 'capsule', hover: 'none', orientation: 'horizontal', size: 'md' };

/** Named starting points: each changes one thing per choice (the mark, or the tab's own fill). */
const PRESETS: { name: string; lab: Lab }[] = [
    { name: 'Glide (new default)', lab: GLIDE },
    { name: 'As it was', lab: { ...GLIDE, motion: 'before' } },
    { name: 'Spring', lab: { ...GLIDE, motion: 'spring' } },
    { name: 'Bounce', lab: { ...GLIDE, motion: 'bounce' } },
    { name: 'Stretch', lab: { ...GLIDE, motion: 'stretch' } },
    { name: 'Sidebar', lab: { ...GLIDE, chrome: 'text', shape: 'rounded', orientation: 'vertical', size: 'lg' } },
    { name: 'Crossfade, no slide', lab: { ...GLIDE, motion: 'fade' } },
    { name: 'Text pills', lab: { ...GLIDE, chrome: 'text' } },
    { name: 'Sidebar', lab: { ...GLIDE, chrome: 'text', shape: 'rounded', orientation: 'vertical' } },
    { name: 'Underline, padded hover', lab: { ...GLIDE, variant: 'underline', hover: 'inside' } },
    { name: 'Underline, hover past the line', lab: { ...GLIDE, variant: 'underline', hover: 'outside' } },
    { name: 'Underline, stretch', lab: { ...GLIDE, variant: 'underline', motion: 'stretch' } },
    { name: 'Side line (side nav)', lab: { ...GLIDE, variant: 'underline', hover: 'inside', orientation: 'vertical' } },
];

const opts = (pairs: [string, string][]) => pairs.map(([value, label]) => ({ value, label }));

/** Tries each motion, fill, shape and hover on live tabs before one becomes the default. */
function TabLab(): JSX.Element {
    const [lab, setLab] = createSignal<Lab>(GLIDE);
    const set = <K extends keyof Lab>(key: K) => (v: string) => setLab({ ...lab(), [key]: v as Lab[K] });
    const same = (a: Lab, b: Lab) => (Object.keys(a) as (keyof Lab)[]).every((k) => a[k] === b[k]);
    const capsule = () => lab().variant === 'capsule';
    return (
        <div class="tab-lab">
            <div class="tab-lab-presets" role="group" aria-label="Presets">
                <For each={PRESETS}>
                    {(p) => (
                        <button type="button" class="button small ghost" aria-pressed={same(p.lab, lab()) ? "true" : "false"} onClick={() => void setLab(p.lab)}>
                            {p.name}
                        </button>
                    )}
                </For>
            </div>
            <div class="tab-lab-controls">
                <Segmented label="Look" value={lab().variant} onValueChange={set('variant')} options={opts([['underline', 'Underline'], ['capsule', 'Capsule']])} />
                <Segmented
                    label="Motion"
                    value={lab().motion}
                    onValueChange={set('motion')}
                    options={opts([['before', 'As it was'], ['glide', 'Glide'], ['spring', 'Spring'], ['bounce', 'Bounce'], ['stretch', 'Stretch'], ['fade', 'Crossfade']])}
                />
                <Show when={capsule()}>
                    <Segmented label="Tabs not chosen" value={lab().chrome} onValueChange={set('chrome')} options={opts([['filled', 'Filled'], ['text', 'Text only']])} />
                    <Segmented label="Shape" value={lab().shape} onValueChange={set('shape')} options={opts([['capsule', 'Capsule'], ['rounded', 'Rounded']])} />
                </Show>
                <Show when={!capsule()}>
                    <Segmented label="Hover" value={lab().hover} onValueChange={set('hover')} options={opts([['none', 'None'], ['outside', 'Past the line'], ['inside', 'Padded tabs']])} />
                </Show>
                <Segmented label="Direction" value={lab().orientation} onValueChange={set('orientation')} options={opts([['horizontal', 'Horizontal'], ['vertical', 'Vertical']])} />
                <Segmented label="Size" value={lab().size} onValueChange={set('size')} options={opts(capsule() ? [['lg', 'Large'], ['md', 'Regular'], ['sm', 'Small']] : [['md', 'Regular'], ['sm', 'Small']])} />
            </div>
            {/* A new key mounts new tabs, so the mark starts over in the new look. */}
            <For each={[JSON.stringify(lab())]}>
                {() => (
                    <div
                        class="tab-lab-stage"
                        data-motion={lab().motion}
                        data-hover={lab().hover}
                        data-orientation={lab().orientation}
                    >
                        <Tabs
                            label="Tab lab"
                            variant={lab().variant}
                            size={lab().size === 'sm' ? 'sm' : lab().size === 'lg' && capsule() ? 'lg' : undefined}
                            chrome={lab().chrome === 'text' ? 'text' : undefined}
                            shape={lab().shape === 'rounded' ? 'rounded' : undefined}
                            orientation={lab().orientation}
                            slide={lab().motion !== 'fade'}
                            tabs={lab().size === 'sm' ? PANELS : LAB_TABS}
                        />
                    </div>
                )}
            </For>
        </div>
    );
}

const LAB_TABS: Tab[] = [
    ...PLAIN,
    { value: 'events', label: 'Upcoming events', panel: note('A longer label: the mark changes width as it moves.') },
    { value: 'about', label: 'About', panel: note('A short one again.') },
];

export const TAB_SPECIMENS: SpecimenMeta[] = [
    {
        id: 'tabs-or-segmented',
        section: 'tabs',
        title: 'Tabs or a segmented control',
        description: 'Different content is tabs; one value for the same content is a segmented control.',
        source: '@ui-sdk/solid/tabs + segmented-control',
        tags: ['tabs', 'segmented', 'radio', 'filter', 'sort'],
        render: () => <WhichOne />,
    },
    {
        id: 'tabs-lab',
        section: 'tabs',
        title: 'Tab lab',
        description: 'Try each motion, fill, shape, hover and direction on live tabs. Presets set a few to start from.',
        source: '@ui-sdk/solid/tabs',
        tags: ['tabs', 'motion', 'vertical', 'sidebar', 'hover', 'stretch', 'spring'],
        render: () => (
            <Specimen
                id="tabs-lab"
                title="Tab lab"
                description="Try each motion, fill, shape, hover and direction on live tabs, with the mouse and with the arrow keys. Presets set a few to start from; As it was is the look before this change."
                source="@ui-sdk/solid/tabs"
                tags={['tabs', 'motion', 'lab']}
            >
                <TabLab />
            </Specimen>
        ),
    },
    {
        id: 'tabs-underline',
        section: 'tabs',
        title: 'Underline tabs',
        description: "The default: a page's sections and a card's panels. Words over a line, the current tab in the accent over a 2 px line with round ends, laid over the separator, that slides.",
        source: '@ui-sdk/solid/tabs',
        tags: ['tabs', 'underline', 'panels'],
        render: () => (
            <Specimen id="tabs-underline" title="Underline tabs" description="The default: a page's sections and a card's panels. Words over a line; the current tab in the accent over a 2 px line with round ends, laid over the separator, that slides to it." source="@ui-sdk/solid/tabs" tags={['tabs', 'underline']}>
                <TabsPair variant="underline" />
            </Specimen>
        ),
    },
    {
        id: 'tabs-capsule',
        section: 'tabs',
        title: 'Capsule tabs',
        description: 'Pills, for tabs among other controls or on a busy surface. The current one has a soft accent fill and edge that slides.',
        source: '@ui-sdk/solid/tabs',
        tags: ['tabs', 'capsule', 'pills', 'panels'],
        render: () => (
            <Specimen id="tabs-capsule" title="Capsule tabs" description="Pills, for tabs among other controls or on a busy surface. The current one has a soft accent fill and edge that slides to it." source="@ui-sdk/solid/tabs" tags={['tabs', 'capsule']}>
                <TabsPair variant="capsule" />
            </Specimen>
        ),
    },
    {
        id: 'tabs-pages',
        section: 'tabs',
        title: 'Tabs that are pages',
        description: "When each tab is its own address (a profile's or a group's sections), the tabs are links in a nav, the current one aria-current, in the same two looks.",
        source: 'controls.css (.u-tabs)',
        tags: ['tabs', 'links', 'navigation', 'route'],
        render: () => (
            <Specimen
                id="tabs-pages"
                title="Tabs that are pages"
                description="When each tab is its own address (a profile's or a group's sections), the tabs are links in a nav, the current one aria-current: the browser's own navigation, and no UI SDK on pages guests open first."
                source="controls.css (.u-tabs)"
                tags={['tabs', 'links', 'navigation']}
            >
                <div class="ui-compare">
                    <div class="ui-compare-col">
                        <h3>Underline</h3>
                        <PageTabs variant="underline" />
                    </div>
                    <div class="ui-compare-col">
                        <h3>Capsule, small</h3>
                        <PageTabs variant="capsule" size="sm" />
                    </div>
                </div>
            </Specimen>
        ),
    },
    {
        id: 'tabs-in-the-app',
        section: 'tabs',
        title: 'Every tab bar in the app',
        description: "Each bar against the rule: what it is, how it's drawn today, and what it becomes.",
        source: 'web/src',
        tags: ['inventory', 'profile', 'group', 'search', 'inbox'],
        render: () => <Bars />,
    },
];
