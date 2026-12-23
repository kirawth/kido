# kido-web

The landing page and the documentation of Kido, at [kido.h4sib.pro](https://kido.h4sib.pro).

```sh
pnpm install
pnpm dev
```

- Pages are in `content/docs`.
- Code samples are in `samples`, a crate of the workspace, so CI compiles them. Pages include a region of a file, marked with `// #region name`. The samples for other frameworks are in `benches/compare`.
- The coverage table is made from `api-coverage.toml` and `spec/openapi.json`.

`pnpm build` writes a static site to `out`. Build what you publish on Linux or macOS. On Windows, Next.js names some prefetched files differently from how it asks for them, so navigation is slower.
