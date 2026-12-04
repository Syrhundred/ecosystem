/**
 * Управляющие сообщения протокола (JSON).
 *
 * Уровни стека (снизу вверх):
 *
 *   1. mDNS/Bonjour — обнаружение (`_ecosystem._tcp`, TXT: id/n/p/v/fp).
 *   2. WebSocket    — транспорт (`ws://<ip>:<port>/eco/v1`), только бинарные фреймы.
 *   3. Noise XX     — шифрование + взаимная аутентификация статическими ключами.
 *   4. Логические фреймы внутри Noise:
 *        0x00 + UTF-8 JSON  → ProtocolMessage (этот файл)
 *        0x01 + заголовок   → FILE_CHUNK (см. binary.ts)
 *
 * Правила совместимости:
 *   - неизвестный `type` игнорируется (ответ ERROR `unsupported_type`, не фатально);
 *   - неизвестные поля игнорируются;
 *   - удалять/менять смысл полей можно только с увеличением PROTOCOL_VERSION.
 */

import type {
  Capabilities,
  ClipboardMimeType,
  DeviceId,
  DeviceInfo,
  MessageId,
  Sha256Hex,
  TransferId,
  UnixMillis,
} from './types';

// ─────────────────────────────────────────────────────────────────────────────
// Конверт
// ─────────────────────────────────────────────────────────────────────────────

export const MESSAGE_TYPES = [
  'HANDSHAKE',
  'HANDSHAKE_ACK',
  'CLIPBOARD_UPDATE',
  'FILE_TRANSFER',
  'PING',
  'PONG',
  'ERROR',
] as const;
export type MessageType = (typeof MESSAGE_TYPES)[number];

/** Общий конверт каждого JSON-сообщения. */
export interface Envelope<T extends MessageType, P> {
  /** Версия протокола отправителя (после HANDSHAKE — согласованная). */
  v: number;
  /** Дискриминатор. */
  type: T;
  /** Уникальный ID сообщения (UUID v4). */
  id: MessageId;
  /** Устройство-отправитель. Должно совпадать с ключом Noise-сессии. */
  from: DeviceId;
  /** Время отправки по часам отправителя. Не использовать для упорядочивания между устройствами. */
  ts: UnixMillis;
  /** ID сообщения, на которое это — ответ (HANDSHAKE_ACK, PONG, ERROR, ответы FILE_TRANSFER). */
  replyTo?: MessageId;
  payload: P;
}

// ─────────────────────────────────────────────────────────────────────────────
// HANDSHAKE / HANDSHAKE_ACK
// ─────────────────────────────────────────────────────────────────────────────

/**
 * Первое сообщение после установки Noise-сессии, от инициатора соединения.
 * Криптографическая аутентификация уже выполнена Noise; HANDSHAKE согласует
 * версию и возможности на уровне приложения.
 */
export interface HandshakePayload {
  device: DeviceInfo;
  /** Диапазон поддерживаемых версий протокола. */
  protocol: { min: number; max: number };
  capabilities: Capabilities;
  /**
   * Одноразовый токен из QR-кода пира (`eco://pair?...&t=`). Доказывает, что
   * инициатор видел экран пира, и заменяет сверку кода спаривания вручную.
   * Отсутствует при обычном переподключении и при подключении по адресу.
   */
  pairingToken?: string;
}

export type HandshakeRejectReason =
  /** Статический ключ не принадлежит спаренному устройству. */
  | 'unpaired'
  /** Пересечения диапазонов версий нет. */
  | 'version_mismatch'
  /** Пользователь заблокировал устройство. */
  | 'blocked'
  /** Превышено число одновременных подключений. */
  | 'busy';

export type HandshakeAckPayload =
  | {
      accepted: true;
      device: DeviceInfo;
      /** Выбранная версия: max(пересечения диапазонов). Дальше все `v` = ей. */
      protocol: number;
      capabilities: Capabilities;
    }
  | {
      accepted: false;
      reason: HandshakeRejectReason;
      /** Для version_mismatch — что поддерживает отвечающая сторона. */
      protocol?: { min: number; max: number };
    };

// ─────────────────────────────────────────────────────────────────────────────
// CLIPBOARD_UPDATE
// ─────────────────────────────────────────────────────────────────────────────

/** Представление, переданное прямо в JSON (сумма items ≤ CLIPBOARD_INLINE_MAX_BYTES). */
export interface ClipboardItemInline {
  delivery: 'inline';
  mime: ClipboardMimeType;
  /** `utf8` для text/*, `base64` для бинарных форматов. */
  encoding: 'utf8' | 'base64';
  data: string;
  /** Размер в байтах *до* кодирования (UTF-8 байты или сырые байты). */
  size: number;
}

/**
 * Представление, байты которого приходят отдельной передачей
 * FILE_TRANSFER c `purpose: "clipboard"` и тем же `transferId`.
 * Получатель пишет в буфер только когда все deferred-представления докачаны
 * и contentHash сошёлся.
 */
export interface ClipboardItemDeferred {
  delivery: 'transfer';
  mime: ClipboardMimeType;
  size: number;
  transferId: TransferId;
  /** Индекс файла в FILE_TRANSFER offer. */
  fileIndex: number;
}

export type ClipboardItem = ClipboardItemInline | ClipboardItemDeferred;

export interface ClipboardUpdatePayload {
  /**
   * SHA-256 канонического представления всех items (см. hash.ts).
   * Используется для дедупликации (одно и то же содержимое от разных путей)
   * и проверки целостности после сборки deferred-частей.
   */
  contentHash: Sha256Hex;
  /**
   * Устройство, на котором пользователь реально скопировал данные.
   * Совпадает с `from`, если нет ретрансляции (например, desktop пересылает
   * с телефона на другой desktop).
   */
  origin: DeviceId;
  /** Момент копирования на origin-устройстве. */
  capturedAt: UnixMillis;
  /** Представления одного и того же содержимого, отсортированные по `mime`. */
  items: ClipboardItem[];
  /**
   * Секретные данные (пароль из менеджера паролей): получатель пишет их с
   * флагом «не сохранять в истории» и не показывает содержимое в UI.
   */
  sensitive?: boolean;
}

// ─────────────────────────────────────────────────────────────────────────────
// FILE_TRANSFER
// ─────────────────────────────────────────────────────────────────────────────
//
// Сценарий (S — отправитель, R — получатель):
//
//   S → R  FILE_TRANSFER { action: "offer" }
//   R → S  FILE_TRANSFER { action: "accept", resumeFrom? }   | { action: "reject" }
//   S → R  FILE_CHUNK × N          (бинарные фреймы, см. binary.ts)
//   R → S  FILE_TRANSFER { action: "ack" }      — периодически, открывает окно
//   R → S  FILE_TRANSFER { action: "complete" } — на каждый файл после проверки sha256
//   любая сторона → FILE_TRANSFER { action: "cancel" }
//
// Управление потоком: S не отправляет больше FILE_TRANSFER_WINDOW_BYTES байт
// сверх последнего подтверждённого `ack.received`.

export interface FileMeta {
  /** Порядковый номер в offer; используется в бинарных чанках. */
  index: number;
  /** Имя без пути. Получатель обязан санитизировать (../, управляющие символы). */
  name: string;
  size: number;
  /** MIME по расширению/сниффингу; `application/octet-stream` по умолчанию. */
  mime: string;
  /** SHA-256 содержимого — проверяется получателем по завершении. */
  sha256: Sha256Hex;
  modifiedAt?: UnixMillis;
}

export type FileTransferPurpose =
  /** Пользователь явно отправил файлы (AirDrop-сценарий). */
  | 'file'
  /** Крупное содержимое буфера обмена (см. ClipboardItemDeferred). */
  | 'clipboard';

export interface FileOffer {
  action: 'offer';
  transferId: TransferId;
  purpose: FileTransferPurpose;
  files: FileMeta[];
  totalSize: number;
  /** Размер чанка, который будет использовать отправитель (≤ capabilities.files.maxChunkBytes). */
  chunkSize: number;
}

export interface FileAccept {
  action: 'accept';
  transferId: TransferId;
  /**
   * Докачка: сколько байт каждого файла уже есть у получателя
   * (ключ — FileMeta.index). Отправитель начнёт с этих смещений.
   */
  resumeFrom?: Record<number, number>;
}

export type FileRejectReason = 'declined' | 'too_large' | 'no_space' | 'busy' | 'disabled';

export interface FileReject {
  action: 'reject';
  transferId: TransferId;
  reason: FileRejectReason;
}

/** Подтверждение приёма (flow control + прогресс в UI отправителя). */
export interface FileAck {
  action: 'ack';
  transferId: TransferId;
  fileIndex: number;
  /** Сколько байт файла принято и записано на диск (непрерывный префикс). */
  received: number;
}

export interface FileComplete {
  action: 'complete';
  transferId: TransferId;
  fileIndex: number;
  /** false — хеш не сошёлся; отправитель может повторить файл. */
  verified: boolean;
}

export type FileCancelReason = 'user' | 'timeout' | 'io_error' | 'hash_mismatch' | 'disconnected';

export interface FileCancel {
  action: 'cancel';
  transferId: TransferId;
  reason: FileCancelReason;
}

export type FileTransferPayload =
  | FileOffer
  | FileAccept
  | FileReject
  | FileAck
  | FileComplete
  | FileCancel;

export type FileTransferAction = FileTransferPayload['action'];

// ─────────────────────────────────────────────────────────────────────────────
// PING / PONG / ERROR
// ─────────────────────────────────────────────────────────────────────────────

/** Keep-alive. WebSocket ping недоступен из JS в React Native — делаем свой. */
export interface PingPayload {
  /** Монотонный счётчик в рамках соединения. */
  seq: number;
}

/** Ответ на PING; `replyTo` = id PING. RTT = now − ts исходного PING. */
export interface PongPayload {
  seq: number;
}

export type ErrorCode =
  | 'bad_message'
  | 'unsupported_type'
  | 'not_handshaken'
  | 'hash_mismatch'
  | 'too_large'
  | 'internal';

export interface ErrorPayload {
  code: ErrorCode;
  message: string;
  /** true — отправитель закроет соединение после этого сообщения. */
  fatal: boolean;
}

// ─────────────────────────────────────────────────────────────────────────────
// Объединение
// ─────────────────────────────────────────────────────────────────────────────

export type HandshakeMessage = Envelope<'HANDSHAKE', HandshakePayload>;
export type HandshakeAckMessage = Envelope<'HANDSHAKE_ACK', HandshakeAckPayload>;
export type ClipboardUpdateMessage = Envelope<'CLIPBOARD_UPDATE', ClipboardUpdatePayload>;
export type FileTransferMessage = Envelope<'FILE_TRANSFER', FileTransferPayload>;
export type PingMessage = Envelope<'PING', PingPayload>;
export type PongMessage = Envelope<'PONG', PongPayload>;
export type ErrorMessage = Envelope<'ERROR', ErrorPayload>;

export type ProtocolMessage =
  | HandshakeMessage
  | HandshakeAckMessage
  | ClipboardUpdateMessage
  | FileTransferMessage
  | PingMessage
  | PongMessage
  | ErrorMessage;

/** Payload по типу сообщения: `PayloadOf<'PING'>` → PingPayload. */
export type PayloadOf<T extends MessageType> = Extract<ProtocolMessage, { type: T }>['payload'];
