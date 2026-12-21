import { ICONS } from '../frame/icons.gen';
export const Glyph = (props: { name: string }) => <svg width="18" innerHTML={ICONS[props.name]} />;
