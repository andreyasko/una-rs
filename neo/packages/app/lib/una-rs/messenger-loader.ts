/**
 * The messenger's adapter (`./messenger`), loaded the first time something
 * needs it: a messenger call, a member's unread count or a message over the
 * socket. Guests' pages don't carry it.
 */
type Messenger = typeof import('./messenger');

let loaded: Promise<Messenger> | null = null;

export function loadMessenger(): Promise<Messenger> {
    loaded ??= import('./messenger');
    return loaded;
}

/** The adapter if something already loaded it, else null. */
export function messengerIfLoaded(): Promise<Messenger> | null {
    return loaded;
}

/** The messenger's per-conversation menu (`messenger.ts` `CONVO_MENU`), known without loading it. */
export const CONVO_MENU = 'bx_messenger_lot_info_menu';
