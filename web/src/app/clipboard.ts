/** Writes `text` to `clipboard`; false when the browser refused it or has none (a page on plain HTTP). */
export async function wrote(clipboard: Pick<Clipboard, 'writeText'> | undefined, text: string): Promise<boolean> {
    if (!clipboard) return false;
    try {
        await clipboard.writeText(text);
        return true;
    } catch {
        return false;
    }
}
