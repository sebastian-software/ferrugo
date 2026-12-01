# ferrugo-node

Node-API bindings for Ferrugo native PDF thumbnails.

The `ferrugo` name on npm is currently reserved. The working binding is
available as a source build from this repository.

The binding exposes the stateless native backend. Each JavaScript call
opens its own document, and rendering uses the Rust engine without PDFium.

## Build from source

The following commands use Node.js 24 with npm and a stable Rust toolchain.
Install your platform's native build tools and start at the root of a Ferrugo
checkout.

```sh
cd crates/ferrugo-node
npm ci
npm run build:debug
npm test
```

`npm ci` installs the tools for building the binding. The build creates a
native `.node` file for your host alongside the JavaScript loader.

From `crates/ferrugo-node`, load the binding you just built and try both calls
against the checkout's sample PDF.

```sh
node --input-type=module <<'JS'
import { readFile } from 'node:fs/promises'
import { render, inspect } from './index.js'

const input = await readFile('../../fixtures/generated/text-page.pdf')
const image = await render(input, { outputFormat: 'png', maxEdge: 256 })
const metadata = await inspect(input)

console.log(image.width, image.height, image.data.length)
console.log(metadata.pageCount)
JS
```

## API

- `render(input, options?)`: renders one page on the Node-API worker pool.
- `inspect(input)`: inspects document metadata on the Node-API worker pool.

`render` accepts the same bounded defaults as the Rust thumbnail facade. Set
`timeoutMs` to override the per-render timeout. JavaScript cancellation is not a
separate API surface in this first binding; use `timeoutMs` for deterministic
render cancellation.

Errors carry stable `code` values matching the Rust thumbnail error class:
`encrypted`, `malformed`, `unsupported`, `timeout`, `cancelled`, or `internal`.
Unsupported-feature errors also carry a `bucket` string. Synchronous option
validation failures use `code: "invalid-argument"`.

## Distribution

The release workflow is configured for the standard napi-rs layout. The main
`ferrugo` package is intended to carry the JS loader and type definitions,
with native binaries in scoped per-platform packages
(`@ferrugo/binding-linux-x64-gnu`, `@ferrugo/binding-darwin-arm64`, ...)
referenced through `optionalDependencies`. npm
installs exactly the binary matching the host `os`/`cpu`/`libc`; there is no
postinstall build step. The platform package sources live under `npm/` and
the generated `index.js`/`index.d.ts` are regenerated during the release
workflow so they always match the released version. All packages are
published through npm trusted publishing (GitHub Actions OIDC) with
provenance attestations.
