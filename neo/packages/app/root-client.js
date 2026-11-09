'use client'
import { Root } from 'app/root'
import { seedFromPage } from 'app/lib/una-rs'
// SSR enabled for faster initial page load - server pre-renders the HTML
// The loading fallback only shows during client-side navigation while chunk loads
/*const RootDyn = dynamic(() => import('app/root').then(m => m.Root), {
    ssr: false,
    loading: () => <Loading />,
})*/
export default function RootClient(props) {
    // una-rs: the catalog and menus the server rendered this page with, so the
    // browser doesn't ask for them again (a no-op on the server and on UNA).
    seedFromPage(props.data?.una_rs)
    //return <RootDyn {...props} />
    return <Root {...props} />
}