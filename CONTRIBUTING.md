# Contribuir a Discord Bot

Gracias por ayudar. El proyecto es MIT y busca mantenerse pequeño, seguro y fácil de correr en servidores modestos.

## Antes de empezar

La puesta en marcha, la verificación exacta y las referencias están en [docs/desarrollo.md](docs/desarrollo.md). En resumen: Rust 1.100.0 fijado, un nodo Lavalink v4 para probar reproducción, `.env` con un bot de pruebas y `cargo test --release --locked` en Windows GNU.

## Normas para un PR

1. Un cambio lógico por PR, con su test.
2. `cargo fmt --all`, `clippy -D warnings`, tests y build en verde; si tocas Studio, `npm run check` y `npm run build`.
3. Nada de secretos: ni tokens, ni `.env`, ni datos de guild en logs o commits.
4. Preserva UTF-8, placeholders y los valores que no se traducen (ver [docs/localizacion.md](docs/localizacion.md)).
5. Describe el qué y el por qué, y enlaza el issue si existe.

## Errores y seguridad

Abre un issue con el comando usado, lo esperado, lo observado y el log con secretos redactados. Para vulnerabilidades, usa el reporte privado de [SECURITY.md](SECURITY.md), no un issue público.