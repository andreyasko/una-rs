/**
 * `Icon` with the whole set: what draws icons takes it from here, and its chunk brings them, so each is drawn with its
 * page. The navigation alone takes it from nav-icon.tsx, with its own icons, as its chunk is in every first view.
 */
import { MORE_ICONS } from './icons-more.gen';
import { adopt, Icon } from './nav-icon';

adopt(MORE_ICONS);
export { Icon };
