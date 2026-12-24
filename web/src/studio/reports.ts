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

/**
 * The picked reports to dismiss: one for each subject, as una-rs closes every open report on the subject with it. A
 * second on the same subject would answer that it is no longer open, or wait on the first.
 */
export function onePerSubject<T extends { id: string; subject_type: string; target_id: string }>(reports: readonly T[], picked: ReadonlySet<string>): string[] {
    const subjects = new Map<string, string>();
    for (const r of reports) {
        const subject = `${r.subject_type}:${r.target_id}`;
        if (picked.has(r.id) && !subjects.has(subject)) subjects.set(subject, r.id);
    }
    return [...subjects.values()];
}
