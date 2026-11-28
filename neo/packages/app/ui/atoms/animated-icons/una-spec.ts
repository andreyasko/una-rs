import type { AnimatedIconComponent, AnimatedIconSpec } from './types';

/** Native: an xymbols animated icon made from a spec (a fork's `customization/animated-icons`). */
export async function fromUnaSpec(spec: AnimatedIconSpec): Promise<AnimatedIconComponent> {
    const { createUnaIcon } = await import('xymbols-react-native/animated');
    return createUnaIcon(spec);
}
