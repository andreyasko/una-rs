/**
 * The search page for a guest, by a door of its own: the guests' pages
 * (pages/resolved.tsx) load with every page una-rs renders, so they carry
 * only this door's name, not the list of the search page's chunks, which
 * would weigh on every takeover (docs/web-member-search.md, "Budgets").
 */
import { lazy } from 'solid-js';
import { patient } from '../app/chunks';

export const Search = lazy(patient(() => import('./screen').then((m) => ({ default: m.Search }))));
