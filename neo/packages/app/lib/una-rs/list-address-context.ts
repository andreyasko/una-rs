import { createContext } from 'react';
import type { ListAddress } from './list-address.types';

/**
 * The address of a native conductor tab that is a page of its own (`/discussions/popular` under
 * `/discussions`, ui/molecules/sections/conductor). A tab switches in place, so the screen's address
 * stays the section's: the lists on the tab read and rewrite the tab's address instead, which
 * reloads that tab and leaves the viewer on it.
 */
export const TabListAddress = createContext<ListAddress | null>(null);
