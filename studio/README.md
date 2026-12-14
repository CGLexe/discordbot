# Discord Bot Studio

App de escritorio (Tauri 2 + Svelte 5 + TypeScript) que controla y amplía Discord Bot por su API HTTP/WS.

- Arquitectura, API y ADRs: [`../docs/arquitectura.md`](../docs/arquitectura.md)
- Operación, variables y modo remoto: [`../docs/operacion.md`](../docs/operacion.md)
- Desarrollo, verificación y prioridades: [`../docs/desarrollo.md`](../docs/desarrollo.md)

## Desarrollo

```sh
npm install
npm run tauri dev
```

## Comprobaciones

```sh
npm run check        # svelte-check + tsc
npm run build        # frontend
npm test             # vitest + jsdom
cd src-tauri && cargo check
cd src-tauri && cargo test --lib
```