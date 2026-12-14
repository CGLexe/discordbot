# Operación

> Configuración, despliegue y seguridad remota. La fuente de las variables es [`.env.example`](../.env.example); si algo no coincide, mandan el código y ese archivo.

Copia `.env.example` a `.env` (ignorado por git). Los secretos se leen solo en tiempo de ejecución; `AppConfig` los redacta en su `Debug` y los errores visibles nunca incluyen detalles internos.

## Variables de entorno

| Variable | Obligatoria | Defecto | Qué hace |
|---|---|---|---|
| `DISCORD_TOKEN` | Sí | — | Token del bot del Discord Developer Portal. **Secreto** |
| `DISCORD_GUILD_ID` | No | vacío | Guild para registrar comandos al instante; vacío registra global (hasta 1 hora) |
| `LAVALINK_HOST` | No | `127.0.0.1` | Host o IP del nodo (`lavalink` dentro de Compose) |
| `LAVALINK_PORT` | No | `2333` | Puerto del nodo |
| `LAVALINK_PASSWORD` | No | `youshallnotpass` | Contraseña del nodo; cámbiala en cualquier despliegue real |
| `LAVALINK_SECURE` | No | `false` | TLS/WSS; acepta `true`/`1`/`yes` y `false`/`0`/`no` |
| `API_ENABLED` | No | `false` (true si hay `API_TOKEN`) | Sirve la API HTTP que usa Studio |
| `API_BIND` | No | `127.0.0.1` | Dirección de la API; fuera de loopback exige `API_TOKEN` explícito |
| `API_PORT` | No | `8787` | Puerto de la API |
| `API_TOKEN` | No | generado | Token Bearer. **Secreto**: si falta, se genera uno de 32 bytes en `data/api_token` con permisos de propietario |
| `DISCORD_OAUTH_CLIENT_ID` | No | vacío | Id de la app OAuth de Discord para el login remoto de Studio; va con el secreto |
| `DISCORD_OAUTH_CLIENT_SECRET` | No | vacío | Secreto de la app OAuth. **Secreto**: sin ambos, `POST /api/v1/auth/discord` responde `503` |
| `ALERT_WEBHOOK_URL` | No | vacío | Webhook de Discord que recibe avisos de Lavalink caído/recuperado. **Secreto** |
| `DISCORD_BOT_DATA_DIR` | No | `data` | Directorio de ajustes, playlists, snapshots, estadísticas y token de la API |
| `DISCORD_BOT_RADIO_EXTRA` | No | vacío | Emisoras extra de `/radio`; formato abajo |
| `RUST_LOG` | No | `info,discordbot=debug` | Directiva de filtro de `tracing-subscriber` para los logs JSON |

Reglas que aplica el código:

- `API_ENABLED` se activa solo si `API_TOKEN` está definido, salvo que se ponga explícitamente.
- Si la API se habilita en una dirección que no es loopback y no hay `API_TOKEN`, la configuración falla al arrancar.
- `DISCORD_OAUTH_CLIENT_ID` y `DISCORD_OAUTH_CLIENT_SECRET` se configuran juntos o ninguno.
- Con `docker-compose.yml`, Compose interpola `${DISCORD_TOKEN:?...}` y `${LAVALINK_PASSWORD:?...}`: ambos deben existir en `.env` aunque el binario ponga un defecto a la contraseña.
- `LAVALINK_SECURE` acepta `true`/`1`/`yes` y `false`/`0`/`no`.
- Los nombres anteriores `WAVEMELO_DATA_DIR` y `WAVEMELO_RADIO_EXTRA` se siguen aceptando como fallback.

## Datos (`DISCORD_BOT_DATA_DIR`)

Por defecto `data/`, relativo al directorio de trabajo. Todo lo persistente vive aquí:

| Archivo | Lo escribe | Contenido |
|---|---|---|
| `settings.json` | Bot | Ajustes por guild: rol DJ, volumen, repetición, 24/7, autoplay y locale |
| `playlists.json` | Bot | Playlists guardadas por usuario |
| `sessions.json` | Bot | Pista actual y cola por guild (máximo 24 horas, 100 pistas) para restaurar con `/join` |
| `stats.json` | Bot | Estadísticas de escucha por usuario (máximo 5000 usuarios, 25 artistas cada uno) |
| `api_token` | API | Token Bearer generado si no se definió `API_TOKEN`; permisos de propietario |
| `api_sessions.json` | API | Sesiones del login OAuth, con caducidad de 12 horas |

La escritura atómica deja temporales `*.json.<pid>.<n>.tmp`; si un archivo es ilegible se aparta como `*.json.corrupt-<fecha>-<n>` y se bloquea su escritura hasta revisarlo. En Windows las ACL se restringen con `icacls`; en Unix se usa el modo `0600` para los secretos. En Compose el volumen es `discordbot-data`: en un despliegue existente, renombra o copia el volumen anterior antes de arrancar.

## Lavalink y radio

- La configuración del nodo está en `deploy/lavalink/application.yml`: plugins, orden de clientes de YouTube, buffers y cipher remoto.
- Las credenciales de LavaSrc (Spotify, Apple Music, Deezer, Tidal…) se configuran ahí, no en las variables del bot; sin credenciales esas fuentes quedan deshabilitadas.
- `POT_REFRESH_INTERVAL` (segundos, defecto `1800`) ajusta cada cuánto el servicio `pot-refresh` renueva el PO Token en Compose; no es una variable del bot.

### Catálogo de radio verificado

Cada URL se cargó a través de **Lavalink 4.2.2** (`loadType: track`) el 2026-12-06 desde la red del proyecto. Cargar no es escuchar: el `loadType` prueba que Lavalink conecta, detecta formato y crea la pista.

| Nombre | Género | URL |
|---|---|---|
| Radio Paradise | rock / world ecléctico | https://stream.radioparadise.com/mp3-128 |
| Radio Paradise Mellow | chill / acústico | https://stream.radioparadise.com/mellow-128 |
| FIP | ecléctico francés | https://icecast.radiofrance.fr/fip-midfi.mp3 |
| FIP Jazz | jazz | https://icecast.radiofrance.fr/fipjazz-midfi.mp3 |
| FIP Groove | funk / groove | https://icecast.radiofrance.fr/fipgroove-midfi.mp3 |
| Radio Swiss Jazz | jazz | https://stream.srg-ssr.ch/m/rsj/mp3_128 |
| Radio Swiss Classic | clásica | https://stream.srg-ssr.ch/m/rsc_de/mp3_128 |
| KEXP | indie / alternativa | https://kexp-mp3-128.streamguys1.com/kexp128.mp3 |

Criterios:

1. Verificar en Lavalink antes de añadir; un HTTP 200 no basta (SomaFM devolvía 200 al navegador y 403 a Java).
2. Preferir HTTPS; aceptar HTTP solo en emisoras comunitarias documentadas.
3. Evitar emisoras con mucha publicidad o locución constante.
4. Re-verificar el catálogo cada cierto tiempo: los streams mueren.
5. Para preferencias personales, usar estaciones extra por configuración en vez de tocar el catálogo del repo.

Descartadas: SomaFM (todas, 403 al user-agent de Java/Lavalink), `https://stream.laut.fm/mexican` (`loadType: empty`) y varias URLs que no cargaron.

### Emisoras extra

`DISCORD_BOT_RADIO_EXTRA` acepta entradas separadas por `;` con cuatro campos separados por `|`: `id|nombre|género|url`.

```sh
DISCORD_BOT_RADIO_EXTRA=lofi|Lo-Fi Gaming|lofi|https://stream.laut.fm/lofi;phonk|Phonk Radio|phonk|https://stream.laut.fm/phonk
```

Se ignoran con un aviso en los logs las entradas a las que les falte un campo, con id o nombre vacío, con URL que no empiece por `http://` o `https://`, o con un id ya usado por el catálogo u otra entrada.

## Arranque

### Docker Compose (recomendado)

```sh
cp .env.example .env          # DISCORD_TOKEN, LAVALINK_PASSWORD y, si usas Studio, API_TOKEN + API_ENABLED=true
docker compose up -d
docker compose logs -f discordbot
```

El stack levanta Lavalink, `yt-cipher`, el proveedor de PO Token y sus dos helpers, y el bot. La API se publica solo en loopback (`127.0.0.1:8787`) desde el servicio `bot`.

¿Solo el stack de audio para un `cargo run` local? `docker compose up -d lavalink` arranca el nodo y sus dependencias y publica `127.0.0.1:2333`.

### Binario

```sh
cargo build --release --locked
docker compose up -d lavalink
./target/release/discordbot
```

El binario solo contiene el bot: Lavalink sigue siendo necesario. Se configura con el `.env` del directorio de trabajo o con `DISCORD_TOKEN`, `LAVALINK_HOST`, `LAVALINK_PORT` y `LAVALINK_PASSWORD` en el entorno.

### Desde el código

La toolchain está fijada en `rust-toolchain.toml` (`1.100.0` con `rustfmt` y `clippy`), así que `rustup` instala la correcta:

```sh
cargo run
```

## Studio remoto y seguridad

Studio local habla con `http://127.0.0.1:8787` y un token estático. En remoto el bot vive en un host y la app se conecta por internet: eso añade transporte seguro, identidad de usuario y disponibilidad.

### Transporte

- Nunca exponer la API en claro fuera de loopback.
- Recomendado: el bot escucha en `127.0.0.1` y un reverse proxy (Caddy, nginx, Traefik) termina TLS con un certificado de Let's Encrypt en un dominio.
- Studio usa `https://` y `wss://`; el cliente HTTP soporta rustls.
- Alternativa sin dominio: un túnel (Tailscale, Cloudflare Tunnel, WireGuard) que mantenga la API privada.

### Identidad y sesiones

| Modo | Quién puede | Cuándo |
|---|---|---|
| Token del dueño | Solo el dueño | Ya (API local) |
| Discord OAuth | Usuarios de Discord con rol por guild | Studio remoto |
| Tokens por dispositivo | Varios dispositivos del dueño | Opcional |

Flujo de login:

1. Studio abre el navegador con el authorize de Discord (scopes `identify`, `guilds`).
2. La API recibe el `code` por loopback (`http://127.0.0.1:3117/callback`, puerto fijo registrado en la app), lo canjea y valida el usuario.
3. La API emite su propio token de sesión opaco, guardado en `data/api_sessions.json`, con caducidad de 12 horas.
4. Cada petición se autoriza contra la guild: el usuario debe pertenecer a ella y tener el rol configurado (manager o DJ).
5. El dueño puede hacer `logout` o revocar sesiones con `POST /api/v1/auth/revoke`.

### Límites, auditoría y disponibilidad

- Rate limit por IP (300/min) y por portador (120/min), con `429 rate_limited` y `Retry-After`.
- `X-Forwarded-For` solo se confía cuando el par de la conexión es el proxy loopback.
- Acciones sensibles (login, logout, revocación, ajustes y playlists) dejan una línea de auditoría con acción y resultado, sin ids ni tokens.
- El bot corre como servicio (systemd o Docker con `restart: unless-stopped`), con health check de la API y del nodo.
- Studio reintenta con backoff (1–30 s) y muestra «reconectando»; el WebSocket se re-suscribe.
- Alertas por webhook de Discord si Lavalink cae.
- Firewall del host y actualizaciones del bot.

Criterio de hecho: un amigo entra desde su PC con su cuenta de Discord, ve solo sus guilds autorizadas y controla la música; sin certificado válido la app no conecta; el dueño puede revocar sesiones.

## Despliegue

El diseño remoto y el reparto de responsabilidades están en la sección anterior; los pasos completos y los artefactos listos están en `deploy/` ([`deploy/Caddyfile`](../deploy/Caddyfile), [`deploy/discordbot.service`](../deploy/discordbot.service)).

### TLS con Caddy

Expón solo el proxy:

```
{$DISCORD_BOT_DOMAIN:studio.example.com} {
    reverse_proxy 127.0.0.1:8787
}
```

El dominio se toma de `DISCORD_BOT_DOMAIN` (no hay fallback al nombre anterior). Caddy obtiene y renueva el certificado automáticamente; el DNS debe apuntar al host y los puertos 80/443 estar abiertos. El proxy debe reenviar `Upgrade`/`Connection` para el WebSocket `/api/v1/events`.

### Servicio systemd

```ini
[Unit]
Description=Discord Bot
After=network-online.target lavalink.service

[Service]
User=discordbot
Group=discordbot
WorkingDirectory=/opt/discordbot
EnvironmentFile=/opt/discordbot/.env
ExecStart=/opt/discordbot/discordbot
Restart=on-failure
RestartSec=5
NoNewPrivileges=true
PrivateTmp=true

[Install]
WantedBy=multi-user.target
```

La unidad real, con hardening completo, está en [`deploy/discordbot.service`](../deploy/discordbot.service).

```sh
sudo systemctl daemon-reload
sudo systemctl enable --now discordbot
journalctl -u discordbot -f
```

### Firewall

| Puerto | Exposición |
|---|---|
| 80/443 | Público (proxy TLS) |
| 8787 | Solo loopback |
| 2333 | Solo loopback (Lavalink) |
| 22 | Restringido a tu IP si es posible |

### Token de la API

- Si `API_TOKEN` no está definido, el bot genera uno en `data/api_token` (permisos de propietario).
- Léelo en el host y pégalo en Studio una vez; no lo compartas.
- Para rotarlo: borra `data/api_token`, reinicia y vuelve a conectar Studio. En remoto, usa un token distinto del local.

### Checklist

- [ ] `.env` con token de Discord, contraseña de Lavalink y `API_TOKEN`.
- [ ] `API_ENABLED=true` y bind en `127.0.0.1`.
- [ ] Proxy TLS con certificado válido.
- [ ] Firewall cerrado salvo 80/443.
- [ ] Servicio con reinicio automático.
- [ ] Studio conecta por `https://` y recibe eventos.
- [ ] Redirect `http://127.0.0.1:3117/callback` registrado en la app OAuth de Discord.
- [ ] `caddy validate` pasa y el certificado es válido.

## Salud y alertas

- `GET /api/v1/health` (con token) responde `200 ok` o `503 degraded` según Lavalink; sirve para monitores de uptime.
- `GET /api/v1/status` añade versión, uptime y número de guilds.
- Con `ALERT_WEBHOOK_URL`, el bot avisa al webhook de Discord en cada transición de Lavalink (caída y recuperación); la URL nunca se registra.
- Ejemplo de cron cada minuto:

```sh
* * * * * curl -fsS -H "Authorization: Bearer $API_TOKEN" https://studio.example.com/api/v1/health > /dev/null || echo "Discord Bot caído" | mail -s "Discord Bot" you@example.com
```

- `journalctl` y el log JSON del bot son la fuente de diagnóstico.

## Actualización

```sh
cd /opt/discordbot
sudo systemctl stop discordbot
# sustituir el binario (build propio o release del repo)
sudo systemctl start discordbot
curl -H "Authorization: Bearer $API_TOKEN" http://127.0.0.1:8787/api/v1/status
```

Con Compose: `docker compose pull && docker compose up -d`. El CHANGELOG del repo recoge los cambios por versión.

## RAM por máquina

| Escenario | Estimación |
|---|---|
| Bot solo | ~4 MiB |
| Bot + Lavalink | ~300 MiB |
| + yt-cipher y PO Token | ~650 MiB |
| VPS mínimo | 1 GB de RAM sobra para el bot y Lavalink |