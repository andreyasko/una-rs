/** The address a list's chips and categories rewrite: its path, its query, and how to go to another. */
export type ListAddress = { path: string; search: URLSearchParams; go: (href: string) => void };
