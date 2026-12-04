/**
 * Типы моста в нативное ядро.
 *
 * Состояние переезжает JSON-строкой, а не типизированной записью: у Rust уже
 * есть serde, конечный потребитель — TypeScript, и так остаётся одно зеркало
 * (`crates/eco-mobile/src/dto.rs` ↔ `packages/client/src/client.ts`), а не
 * ещё и ручное дерево Kotlin-записей посередине.
 */

export type EcoCoreEvents = {
  /** Полный снимок состояния — аналог события `eco://state` на десктопе. */
  onState: (event: { json: string }) => void;
  /** Разовое уведомление: `kind` = toast | error | attention. */
  onEvent: (event: { kind: string; payload: string }) => void;
};

/** Всё, чего ядро не знает само: у Android нет ни hostname, ни путей. */
export interface EcoStartConfig {
  deviceName: string;
  model: string | null;
  appVersion: string;
  /** `context.filesDir`: ключи устройства и список спаренных. */
  dataDir: string;
  /** Куда складывать принятые файлы. */
  downloadDir: string;
  autoCopy: boolean;
}
