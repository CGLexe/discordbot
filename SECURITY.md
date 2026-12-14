# Seguridad de Discord Bot

## Versiones soportadas

Se aplican parches a la última versión publicada y a la rama principal.

## Reportar una vulnerabilidad

Usa el reporte privado de vulnerabilidades de GitHub (pestaña Security → «Report a vulnerability»). No abras un issue público para una sospecha de vulnerabilidad.

Incluye:

- versión o commit afectado,
- impacto y modelo de atacante,
- pasos de reproducción,
- logs redactados que confirmen el problema.

Nunca incluyas un token real de Discord, cookies ni datos personales sin redactar.

## Política de secretos

- Los tokens van en `.env` o en el entorno del despliegue, nunca al repositorio.
- `cookies.txt` y similares se quedan fuera del repo; `.gitignore` ya los excluye.
- Los logs nunca incluyen tokens, cookies ni URLs firmadas.
- Si un secreto se filtra, rótalo y revisa los accesos.