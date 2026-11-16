/**
 * The arguments of the footer's copyright line, as UNA's `BxBaseMenuFooter::getCopyright` fills
 * them: `menu.copyright` ("© {year} {owner}. All rights reserved.") takes the owner without its
 * trailing full stops, so "Acme Inc." doesn't end in "..", and `menu.copyright_short`
 * ("© {year} {owner}") takes the name as it is.
 */
export function copyrightArgs(owner: string, year: number, short = false): { year: number; owner: string } {
    const name = owner.trim();
    return { year, owner: short ? name : name.replace(/\.+$/, '') };
}
