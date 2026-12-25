/**
 * The names of a form's controls that hold something the browser can't read (half a date, a word in a number field):
 * their value reads as empty, so sent as it is it would erase what was saved, or go unsaid.
 */
export function unfinished(root: HTMLFormElement): string[] {
    const names = new Set<string>();
    for (const control of Array.from(root.elements)) {
        const c = control as HTMLInputElement;
        if (c.name && c.validity?.badInput) names.add(c.name);
    }
    return [...names];
}
