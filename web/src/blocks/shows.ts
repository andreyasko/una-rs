type Answered = { kind: string; error?: unknown; data?: unknown };

/**
 * Whether a block answered with something to show. Who replied in a discussion is nobody until someone does, and a side
 * column of that alone isn't drawn, so the discussion takes the page as one without a column does (`frame_layout` in
 * crates/una-web says the same of the server's page).
 */
export const showsSomething = (b: Answered): boolean => !b.error && b.data != null && !(b.kind === 'discussions.participants' && Array.isArray(b.data) && b.data.length === 0);
