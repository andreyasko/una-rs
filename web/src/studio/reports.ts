/**
 * The moderation screen's small rules (moderation.tsx), apart from its
 * drawing so a test runs them as they are (scripts/test-studio.mjs).
 */

/** The types of subject a moderator may narrow the list to; worded as `web.studio.moderation.type.<type>`. */
export const TYPES = ['content', 'profile', 'group', 'message'] as const;

/** Whether an action asks first: a delete goes for everyone and can't be undone. */
export const asksFirst = (action: string) => action === 'delete';

/** Whether an action's button is drawn as a danger: everything but dismissing, which changes nothing of the subject. */
export const destructive = (action: string) => action !== 'dismiss';
