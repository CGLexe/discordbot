import { describe, expect, it } from 'vitest';
import {
  clearedQuery,
  errorCode,
  explain,
  formatDuration,
  parseBotEvent,
  playerEventData,
  sessionDisplayName,
  sessionExpired,
  unauthorized
} from './api';

describe('explain', () => {
  it('traduce usando el code del problem JSON', () => {
    expect(explain('The queue is full. Wait for a few tracks to play. [queue_full 409]')).toBe('La cola está llena.');
    expect(explain('No active player in this guild. [no_player 409]')).toBe(
      'No hay reproductor: únete a un canal de voz desde Discord con /join.'
    );
    expect(explain('Volume must be between 0 and 150. [invalid_volume 400]')).toBe('El volumen debe estar entre 0 y 150.');
  });

  it('cae al mensaje original si el code no tiene traducción', () => {
    const raw = 'Something exploded. [weird_code 500]';
    expect(explain(raw)).toBe(raw);
  });

  it('cae al mensaje original si no hay code', () => {
    const raw = 'No se pudo conectar con el bot: connection refused';
    expect(explain(raw)).toBe(raw);
    expect(explain('Algo falló [ 400]')).toBe('Algo falló [ 400]');
  });
});

describe('errorCode', () => {
  it('extrae el code del resumen que arma Tauri', () => {
    expect(errorCode('Esa posición no existe. [invalid_index 400]')).toBe('invalid_index');
    expect(errorCode('mensaje [ 500]')).toBeNull();
    expect(errorCode('sin corchetes')).toBeNull();
  });
});

describe('eventos del websocket', () => {
  it('decodifica un objeto JSON', () => {
    expect(parseBotEvent('{"type":"player","guild":"1"}')).toEqual({ type: 'player', guild: '1' });
  });

  it('ignora payloads que no son objetos', () => {
    expect(parseBotEvent('no es json')).toBeNull();
    expect(parseBotEvent('42')).toBeNull();
    expect(parseBotEvent('null')).toBeNull();
    expect(parseBotEvent('[1,2]')).toBeNull();
  });

  it('devuelve los datos player solo del servidor pedido', () => {
    const payload = JSON.stringify({ type: 'player', guild: '1', data: { volume: 10 } });
    expect(playerEventData(payload, '1')).toEqual({ volume: 10 });
    expect(playerEventData(payload, '2')).toBeNull();
    expect(playerEventData(payload, null)).toBeNull();
    expect(playerEventData(JSON.stringify({ type: 'queue', guild: '1', data: {} }), '1')).toBeNull();
    expect(playerEventData(JSON.stringify({ type: 'player', guild: '1' }), '1')).toBeNull();
    expect(playerEventData('roto', '1')).toBeNull();
  });
});

describe('formatDuration', () => {
  it('formatea minutos y horas', () => {
    expect(formatDuration(0)).toBe('0:00');
    expect(formatDuration(65_000)).toBe('1:05');
    expect(formatDuration(3_725_000)).toBe('1:02:05');
  });

  it('muestra --:-- cuando la duración es desconocida', () => {
    expect(formatDuration(null)).toBe('--:--');
    expect(formatDuration(Number.NaN)).toBe('--:--');
    expect(formatDuration(-1)).toBe('--:--');
  });
});

describe('sesión', () => {
  it('detecta la caducidad por expires_at (segundos Unix)', () => {
    const now = 1_700_000_000_000;
    expect(sessionExpired(1_700_000_000, now)).toBe(true);
    expect(sessionExpired(1_700_000_001, now)).toBe(false);
    expect(sessionExpired(null, now)).toBe(false);
  });

  it('muestra global_name, luego username y por último el id', () => {
    expect(sessionDisplayName({ user_id: '42', username: 'foo', global_name: 'Foo Bar' })).toBe(
      'Foo Bar'
    );
    expect(sessionDisplayName({ user_id: '42', username: 'foo' })).toBe('foo');
    expect(sessionDisplayName({ user_id: '42', username: 'foo', global_name: '  ' })).toBe('foo');
    expect(sessionDisplayName({ user_id: '42' })).toBe('42');
    expect(sessionDisplayName(null)).toBe('');
    expect(sessionDisplayName(undefined)).toBe('');
  });

  it('reconoce un 401 o el code unauthorized', () => {
    expect(unauthorized('El bot rechazó el token (401).')).toBe(true);
    expect(unauthorized('Missing or invalid bearer token. [unauthorized 401]')).toBe(true);
    expect(unauthorized('La cola está llena. [queue_full 409]')).toBe(false);
    expect(unauthorized('error 4010 del puerto')).toBe(false);
  });
});

describe('clearedQuery', () => {
  it('solo limpia la búsqueda si la acción tuvo éxito', () => {
    expect(clearedQuery('lofi', true)).toBe('');
    expect(clearedQuery('lofi', false)).toBe('lofi');
  });
});
