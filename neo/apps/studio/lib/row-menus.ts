/**
 * What the Menus app works out about a menu a list uses for its rows
 * (`post_row`, `discussion_row`: the `menus` of `listRowActions`): the
 * actions it may hold and the item that offers one. No imports but types,
 * so the tests run it as it is.
 */
import type { Schema } from 'una-rs-client';

export type Catalog = Schema<'RowActionCatalog'>;
export type ActionInfo = Schema<'RowActionInfo'>;
type Link = Schema<'LinkInput'>;

/**
 * The actions a row menu picks from: those of its subject that show in a
 * list that uses it (una-rs's `RowMenuSpec::takes`). `null` when `name`
 * isn't a row menu, so it holds links.
 */
export function actionsFor(catalog: Catalog, name: string): ActionInfo[] | null {
    const menu = catalog.menus.find((m) => m.name === name);
    if (!menu) return null;
    const shows = (a: ActionInfo) => !menu.lists.length || !a.lists.length || a.lists.some((l) => menu.lists.includes(l));
    return catalog.actions.filter((a) => a.subject === menu.subject && shows(a));
}

/**
 * [`actionsFor`], for a menu stored as `kind`: an action menu the catalog
 * doesn't list (its module isn't in this build) picks from nothing, and is
 * never edited as links.
 */
export function rowChoices(catalog: Catalog, name: string, kind?: string): ActionInfo[] | null {
    return actionsFor(catalog, name) ?? (kind === 'actions' ? [] : null);
}

/** The action an item offers, or `null` for a link. */
export function actionOf(link: Link): string | null {
    return link.target.type === 'row_action' ? link.target.action : null;
}

/** The actions not in the menu yet, in the catalog's order. */
export function unusedActions(choices: ActionInfo[], items: Link[]): ActionInfo[] {
    return choices.filter((a) => !items.some((i) => actionOf(i) === a.name));
}

/**
 * An action's name in plain words, from the state a row starts in
 * (`social.favorite` → "Favorite", `events.rsvp` → "Attend"). Studio has
 * no message catalog; clients word rows by `row_action.<name>`.
 */
export function actionLabel(action: Pick<ActionInfo, 'name' | 'states'>): string {
    const word = action.states[0] ?? action.name.split('.').pop() ?? action.name;
    const spaced = word.replace(/[_-]+/g, ' ').trim();
    return spaced ? spaced[0]!.toUpperCase() + spaced.slice(1) : action.name;
}

/** A row menu's item for `action`, keeping who sees `from`, on which platforms and screens, and whether it shows. */
export function actionLink(action: Pick<ActionInfo, 'name' | 'states'>, from?: Link): Link {
    return {
        label: actionLabel(action).slice(0, 100),
        label_key: `row_action.${action.name}`,
        icon: null,
        target: { type: 'row_action', action: action.name },
        visible_to: from?.visible_to ?? null,
        platforms: from?.platforms ?? null,
        hidden_on: from?.hidden_on ?? [],
        enabled: from?.enabled ?? true,
    };
}
