import { problemOf, worded, type Schema } from './api';

export type AdminLanguage = Schema<'AdminLanguage'>;
export type AdminLanguages = Schema<'AdminLanguages'>;
export type Direction = Schema<'Direction'>;
export type { MessageKey } from './key-rows';

/** How the keys of a language are narrowed; `overridden` is what Studio calls "Changed". */
export type KeyState = 'all' | 'missing' | 'overridden' | 'orphaned';

export const DIRECTIONS: { id: Direction; title: string }[] = [
    { id: 'ltr', title: 'Left to right' },
    { id: 'rtl', title: 'Right to left' },
];

export function directionTitle(direction: Direction): string {
    return DIRECTIONS.find((d) => d.id === direction)?.title ?? direction;
}

const ORDER_CHANGED = 'The site’s languages changed meanwhile, perhaps in another window. This is their order now; move them again.';

/**
 * Studio's words for what una-rs refuses about languages and their messages:
 * by the problem's code, and by the code of a field's refusal. A code that
 * means different things under different fields is listed as `field:code`,
 * which wins; one Studio has no words for is told in the server's.
 */
const PROBLEMS: Record<string, string> = {
    language_exists: 'The site already has that language. If it’s built in and not served, switch it on in the list.',
    language_limit: 'The site has added 50 languages, the most it may. Delete one it doesn’t use first.',
    language_is_default: 'The default language is always served, and a site always serves one. Choose another default first.',
    language_builtin: 'This language is built in: it can be switched off, but not deleted.',
    payload_too_large: 'That is more than the server takes in one request, 2 MB. Split the file in two.',
    locale_not_served: 'Only a language the site serves can be its default. Serve it first.',
    unserved_locale: 'The site has no such language.',
    invalid_locale: 'A language tag is two or three letters, then optional parts after hyphens: fr, pt-br, zh-hant.',
    'title:invalid_length': 'A name is 1 to 60 characters, none of them a control or an invisible formatting character.',
    'position:out_of_range': 'The list has no room at that place. Move another language instead.',
    'locales:incomplete': ORDER_CHANGED,
    'locales:unserved_locale': ORDER_CHANGED,
    'locales:invalid_locale': ORDER_CHANGED,
    duplicate: ORDER_CHANGED,
    required: 'Write the message.',
    too_long: 'A message is at most 10,000 characters.',
    'q:too_long': 'Search for 200 characters at most.',
    invalid_characters: 'It has a character that can’t be shown. Only line breaks and tabs may be used besides text.',
    invalid_placeholder: 'Write an argument as {name} and a brace itself as {{. A key of your own takes no arguments.',
    invalid_plural: 'A plural isn’t written right. Write it as {count, plural, one {…} other {…}}: each form once, “other” always among them, and no } or other plural inside a form’s text.',
    unknown_argument: 'It names an argument this message doesn’t take.',
    unknown_key: 'No message has that key. Keys of your own start with custom.',
    invalid_key: 'A key of your own is custom. and up to 193 letters, digits, dots, hyphens and underscores.',
    too_many: 'The language would have more than 2,000 keys of its own, the most it may have.',
    too_many_entries: 'One import takes 5,000 messages at most. Split the file in two.',
};

/** Studio's sentence for a field's refusal, or the server's own words when Studio has none. */
export function reasonFor(refusal: { field: string; code: string; message: string }): string {
    // `locales.3` is a place in the list `locales`.
    const field = refusal.field.replace(/\.\d+$/, '');
    return PROBLEMS[`${field}:${refusal.code}`] ?? PROBLEMS[refusal.code] ?? refusal.message.replace(/`/g, '');
}

/** One sentence for a refused change to a language or a message, or for a request that didn't get through. */
export function languageProblem(error: unknown): string {
    // `fetch` rejects with a TypeError when the server can't be reached.
    if (error instanceof TypeError) return 'Studio couldn’t reach the server. Check the connection and try again.';
    const problem = problemOf(error);
    if (problem?.code && PROBLEMS[problem.code]) return PROBLEMS[problem.code]!;
    const first = problem?.errors?.[0];
    if (first) return reasonFor(first);
    // An answer too large for the server, or for something in front of it, may come without a problem document.
    if (problem?.status === 413) return PROBLEMS.payload_too_large!;
    return worded(error, PROBLEMS);
}

/** The refusal of one field, in Studio's words; `undefined` when that field wasn't refused. */
export function fieldProblem(error: unknown, field: string): string | undefined {
    const found = problemOf(error)?.errors?.find((e) => e.field === field);
    return found ? reasonFor(found) : undefined;
}

const NAME_ISSUES = {
    length: 'A name is 1 to 60 characters.',
    characters: 'The name has a character that can’t be used: a control or an invisible formatting character. Type the name again without it.',
};

/** What to say under a language's name: `issue` is what Studio itself sees wrong with it, `error` a refusal by una-rs. */
export function nameProblem(issue: keyof typeof NAME_ISSUES | null, error: unknown): string | undefined {
    if (issue) return NAME_ISSUES[issue];
    return fieldProblem(error, 'title');
}
