/**
 * Ссылка для подключения по QR-коду (телефон сканирует экран компьютера):
 *
 *   eco://pair?v=1&id=<DeviceId>&fp=<отпечаток ключа>&n=<имя>&a=<ip:port>,<ip:port>&t=<токен>
 *
 * QR — внеполосный канал, и он аутентифицирует стороны в обе стороны сразу:
 * отпечаток убеждает клиента, что Noise-ключ пира тот самый, что показан на
 * экране (защита от подмены адреса), а одноразовый токен убеждает пира, что
 * клиент этот экран видел. Поэтому сверять код спаривания вручную не нужно.
 *
 * Токен необязателен: ссылка без него (старая версия, ручной ввод адреса)
 * возвращает спаривание к сверке кода на обоих устройствах.
 */

import { isUuid } from './ids';
import { isPairingToken } from './pairing';
import type { DeviceId } from './types';

export interface PairingLink {
  deviceId: DeviceId;
  /** 32 hex-символа: первые 16 байт SHA-256 статического ключа. */
  fingerprint: string;
  name: string;
  /** `host:port`, в порядке предпочтения. */
  addresses: string[];
  /** Одноразовый токен спаривания; без него потребуется сверка кода. */
  token?: string;
}

const SCHEME = 'eco://pair';

// URLSearchParams в React Native реализован не полностью (нет get()),
// поэтому query-строку собираем и разбираем вручную.
export function buildPairingLink(link: PairingLink): string {
  const params: [string, string][] = [
    ['v', '1'],
    ['id', link.deviceId],
    ['fp', link.fingerprint],
    ['n', link.name],
    ['a', link.addresses.join(',')],
  ];
  if (link.token !== undefined) params.push(['t', link.token]);
  return `${SCHEME}?${params.map(([k, v]) => `${k}=${encodeURIComponent(v)}`).join('&')}`;
}

function parseQuery(query: string): Map<string, string> {
  const out = new Map<string, string>();
  for (const pair of query.split('&')) {
    const eq = pair.indexOf('=');
    if (eq <= 0) continue;
    try {
      out.set(pair.slice(0, eq), decodeURIComponent(pair.slice(eq + 1).replace(/\+/g, ' ')));
    } catch {
      // битая %-последовательность — параметр пропускаем
    }
  }
  return out;
}

export function parsePairingLink(text: string): PairingLink | null {
  if (!text.startsWith(`${SCHEME}?`)) return null;
  const params = parseQuery(text.slice(SCHEME.length + 1));
  const id = params.get('id') ?? '';
  const fp = params.get('fp') ?? '';
  const addresses = (params.get('a') ?? '').split(',').filter((a) => /^[\w.:[\]-]+:\d{1,5}$/.test(a));
  if (params.get('v') !== '1' || !isUuid(id) || !/^[0-9a-f]{32}$/.test(fp) || addresses.length === 0) return null;
  // Битый токен не повод отвергать ссылку: спаривание просто вернётся к сверке кода.
  const token = params.get('t');
  return {
    deviceId: id as DeviceId,
    fingerprint: fp,
    name: (params.get('n') ?? '').slice(0, 63),
    addresses,
    ...(isPairingToken(token) && { token }),
  };
}
