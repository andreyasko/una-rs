import type { NextConfig } from 'next';

/** The una-rs server Studio manages. The browser reaches it through `/api/v1` here. */
const UNA_RS_URL = (process.env.UNA_RS_URL || 'http://127.0.0.1:8080').replace(/\/+$/, '');

const config: NextConfig = {
    poweredByHeader: false,
    transpilePackages: ['una-rs-client'],
    // Same origin for the API: una-rs's session and CSRF cookies stay first-party.
    async rewrites() {
        return [{ source: '/api/v1/:path*', destination: `${UNA_RS_URL}/api/v1/:path*` }];
    },
};

export default config;
