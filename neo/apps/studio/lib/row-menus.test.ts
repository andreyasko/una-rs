import test from 'node:test';
import assert from 'node:assert/strict';
import { actionLabel, actionLink, actionOf, actionsFor, rowChoices, unusedActions, type ActionInfo, type Catalog } from './row-menus.ts';

function action(name: string, over: Partial<ActionInfo> = {}): ActionInfo {
    return { name, module: name.split('.')[0]!, subject: 'content', lists: [], states: [name.split('.').pop()!], enabled: true, ...over };
}

const catalog: Catalog = {
    actions: [
        action('social.edit'),
        action('social.favorite', { states: ['favorite', 'favorited'] }),
        action('discussions.pin', { lists: ['discussions'], states: ['pin', 'pinned'] }),
        action('events.rsvp', { lists: ['events'], states: ['attend', 'attending'] }),
        action('connections.follow', { subject: 'profile', states: ['follow', 'following'] }),
    ],
    menus: [
        { name: 'post_row', subject: 'content', lists: ['posts'] },
        { name: 'event_row', subject: 'content', lists: ['events'] },
        { name: 'discussion_row', subject: 'content', lists: ['discussions'] },
        { name: 'any_content', subject: 'content', lists: [] },
        { name: 'profile_row', subject: 'profile', lists: [] },
    ],
};

const names = (list: ActionInfo[] | null) => list?.map((a) => a.name) ?? null;

test('a menu that is not a row menu holds links', () => {
    assert.equal(actionsFor(catalog, 'footer'), null);
    assert.equal(rowChoices(catalog, 'footer', 'links'), null);
});

test('an action menu whose module this build lacks is still a row menu, with nothing to add', () => {
    assert.deepEqual(rowChoices(catalog, 'album_row', 'actions'), []);
    assert.deepEqual(names(rowChoices(catalog, 'event_row', 'actions')), names(actionsFor(catalog, 'event_row')));
    // Not saved yet: the catalog decides.
    assert.deepEqual(names(rowChoices(catalog, 'post_row')), names(actionsFor(catalog, 'post_row')));
});

test('a row menu takes its subject’s actions that show in one of its lists', () => {
    assert.deepEqual(names(actionsFor(catalog, 'post_row')), ['social.edit', 'social.favorite']);
    assert.deepEqual(names(actionsFor(catalog, 'event_row')), ['social.edit', 'social.favorite', 'events.rsvp']);
    assert.deepEqual(names(actionsFor(catalog, 'discussion_row')), ['social.edit', 'social.favorite', 'discussions.pin']);
    assert.deepEqual(names(actionsFor(catalog, 'profile_row')), ['connections.follow']);
});

test('a row menu for every list of its subject takes every action of it', () => {
    assert.deepEqual(names(actionsFor(catalog, 'any_content')), ['social.edit', 'social.favorite', 'discussions.pin', 'events.rsvp']);
});

test('an item offers its action; a link offers none', () => {
    assert.equal(actionOf({ label: 'Pin', target: { type: 'row_action', action: 'discussions.pin' } }), 'discussions.pin');
    assert.equal(actionOf({ label: 'Home', target: { type: 'route', path: '/' } }), null);
});

test('the unused actions are those no item offers yet, in order', () => {
    const choices = actionsFor(catalog, 'event_row')!;
    const items = [actionLink(choices[1]!), { label: 'Odd', target: { type: 'route' as const, path: '/' } }];
    assert.deepEqual(names(unusedActions(choices, items)), ['social.edit', 'events.rsvp']);
});

test('an action is named by the state its rows start in', () => {
    assert.equal(actionLabel(action('events.rsvp', { states: ['attend', 'attending'] })), 'Attend');
    assert.equal(actionLabel(action('social.favorite', { states: ['favorite', 'favorited'] })), 'Favorite');
    assert.equal(actionLabel(action('a.mark_read', { states: [] })), 'Mark read');
});

test('an action’s item is worded by the catalog and keeps who sees the item it replaces, and where', () => {
    const rsvp = actionLink(action('events.rsvp', { states: ['attend', 'attending'] }), {
        label: 'Old',
        icon: 'pencil',
        target: { type: 'row_action', action: 'social.edit' },
        visible_to: ['moderator'],
        platforms: ['web'],
        hidden_on: ['phone'],
        enabled: false,
    });
    assert.deepEqual(rsvp, {
        label: 'Attend',
        label_key: 'row_action.events.rsvp',
        icon: null,
        target: { type: 'row_action', action: 'events.rsvp' },
        visible_to: ['moderator'],
        platforms: ['web'],
        hidden_on: ['phone'],
        enabled: false,
    });
    const fresh = actionLink(action('social.edit'));
    assert.equal(fresh.visible_to, null);
    assert.equal(fresh.enabled, true);
    assert.deepEqual([fresh.platforms, fresh.hidden_on], [null, []]);
});
