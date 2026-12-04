/**
 * Порядок адресов, по которым телефон пробует достучаться до компьютера.
 *
 * Expo Go не умеет mDNS, поэтому телефон помнит IP компьютера с прошлой
 * сессии. IP живёт до первой смены аренды DHCP — после неё спаренный
 * компьютер недостижим, пока не отсканируешь новый QR-код.
 *
 * Но узел анонсирует себя в mDNS под именем `<DeviceId>.local`
 * (`crates/eco-net/src/discovery.rs`), а `.local` разрешает системный
 * резолвер iOS (Bonjour) — обычным WebSocket, без нативного модуля. Имя
 * переживает смену адреса, поэтому оно идёт **после** известных IP: те
 * быстрее, а неудачный резолв стоит таймаута соединения.
 */

/** Имя, под которым узел анонсирует себя в mDNS. */
export function mdnsHost(deviceId: string): string {
  return `${deviceId}.local`;
}

/** Числовой адрес (IPv4 или `[IPv6]`) резолва не требует. */
function isIpLiteral(address: string): boolean {
  return /^\d{1,3}(\.\d{1,3}){3}:\d{1,5}$/.test(address) || address.startsWith('[');
}

/** Порт из `host:port` или `[v6]:port`; `null`, если его нет. */
function portOf(address: string): string | null {
  const colon = address.lastIndexOf(':');
  if (colon < 0) return null;
  const port = address.slice(colon + 1);
  return /^\d{1,5}$/.test(port) ? port : null;
}

/**
 * Кандидаты для подключения: сначала известные числовые адреса, затем имена
 * из хранилища, затем `<DeviceId>.local` на всех виденных портах.
 *
 * Без `deviceId` (подключение по адресу вручную) добавить нечего — имя
 * строится именно из него.
 */
export function connectionCandidates(addresses: string[], deviceId: string | null): string[] {
  const seen = new Set<string>();
  const literals: string[] = [];
  const hostnames: string[] = [];
  for (const address of addresses) {
    const trimmed = address.trim();
    if (!trimmed || seen.has(trimmed)) continue;
    seen.add(trimmed);
    (isIpLiteral(trimmed) ? literals : hostnames).push(trimmed);
  }

  const fallbacks: string[] = [];
  if (deviceId) {
    const host = mdnsHost(deviceId);
    for (const port of new Set(addresses.map(portOf).filter((p): p is string => p !== null))) {
      const candidate = `${host}:${port}`;
      if (!seen.has(candidate)) {
        seen.add(candidate);
        fallbacks.push(candidate);
      }
    }
  }
  return [...literals, ...hostnames, ...fallbacks];
}
