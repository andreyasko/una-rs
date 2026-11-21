// A page never imports UI SDK; it imports a wrapper (lazily).
export const Menu = () => import('../ui/menu');
