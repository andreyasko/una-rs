# una-rs-client

Types and a fetch client for the [una-rs](https://github.com/unacms/una-rs)
API, generated from its OpenAPI document with
[openapi-typescript](https://openapi-ts.dev) and called with
[openapi-fetch](https://openapi-ts.dev/openapi-fetch/).

```ts
import { unaRsClient } from 'una-rs-client';

const api = unaRsClient('https://site.example');
const { data, error } = await api.GET('/api/v1/layout/resolve', { params: { query: { path: '/posts' } } });
```

Regenerate after the API changes, from a una-rs checkout next to the UNA
one or from a running server:

```bash
yarn workspace una-rs-client generate
```

```bash
UNA_RS_OPENAPI=http://localhost:8091/api/v1/openapi.json yarn workspace una-rs-client generate
```
