/**
 * Сборка и проверка CLIPBOARD_UPDATE: решает, какие представления идут
 * inline в JSON, а какие — отдельной бинарной передачей.
 */

import { CLIPBOARD_INLINE_MAX_BYTES } from './constants';
import { bytesToBase64, utf8Decode } from './encoding';
import { computeContentHash, inlineItemBytes, type HashableRepresentation } from './hash';
import { newTransferId } from './ids';
import type { ClipboardItem, ClipboardUpdatePayload } from './messages';
import type { DeviceId, TransferId, UnixMillis } from './types';

export interface ClipboardDraft {
  payload: ClipboardUpdatePayload;
  /**
   * Если не пусто — после CLIPBOARD_UPDATE нужно отправить FILE_TRANSFER offer
   * с этим `transferId`, `purpose: "clipboard"` и файлами в указанном порядке.
   */
  deferred: { transferId: TransferId; files: { fileIndex: number; mime: string; bytes: Uint8Array }[] } | null;
}

export interface BuildClipboardOptions {
  origin: DeviceId;
  capturedAt: UnixMillis;
  sensitive?: boolean;
  inlineMaxBytes?: number;
}

/**
 * Текстовые представления получают приоритет на inline (они маленькие и
 * нужны получателю сразу), бинарные уходят в передачу, если не влезают.
 */
export function buildClipboardUpdate(
  representations: readonly HashableRepresentation[],
  { origin, capturedAt, sensitive, inlineMaxBytes = CLIPBOARD_INLINE_MAX_BYTES }: BuildClipboardOptions,
): ClipboardDraft {
  if (representations.length === 0) throw new Error('clipboard content is empty');

  const byPriority = [...representations].sort(
    (a, b) => Number(!a.mime.startsWith('text/')) - Number(!b.mime.startsWith('text/')),
  );

  let inlineBudget = inlineMaxBytes;
  let transferId: TransferId | null = null;
  const deferredFiles: NonNullable<ClipboardDraft['deferred']>['files'] = [];
  const items: ClipboardItem[] = [];

  for (const rep of byPriority) {
    const isText = rep.mime.startsWith('text/');
    if (rep.bytes.length <= inlineBudget) {
      inlineBudget -= rep.bytes.length;
      items.push({
        delivery: 'inline',
        mime: rep.mime,
        encoding: isText ? 'utf8' : 'base64',
        data: isText ? utf8Decode(rep.bytes) : bytesToBase64(rep.bytes),
        size: rep.bytes.length,
      });
    } else {
      transferId ??= newTransferId();
      const fileIndex = deferredFiles.length;
      deferredFiles.push({ fileIndex, mime: rep.mime, bytes: rep.bytes });
      items.push({ delivery: 'transfer', mime: rep.mime, size: rep.bytes.length, transferId, fileIndex });
    }
  }

  items.sort((a, b) => (a.mime < b.mime ? -1 : 1));

  return {
    payload: {
      contentHash: computeContentHash(representations),
      origin,
      capturedAt,
      items,
      ...(sensitive && { sensitive: true }),
    },
    deferred: transferId ? { transferId, files: deferredFiles } : null,
  };
}

/**
 * Собирает все представления (inline + докачанные) и сверяет contentHash.
 * `transferred` — байты deferred-представлений по `fileIndex`.
 * Возвращает null, если чего-то не хватает или хеш не сошёлся.
 */
export function resolveClipboardUpdate(
  payload: ClipboardUpdatePayload,
  transferred: ReadonlyMap<number, Uint8Array> = new Map(),
): HashableRepresentation[] | null {
  const reps: HashableRepresentation[] = [];
  for (const item of payload.items) {
    if (item.delivery === 'inline') {
      const bytes = inlineItemBytes(item);
      if (bytes.length !== item.size) return null;
      reps.push({ mime: item.mime, bytes });
    } else {
      const bytes = transferred.get(item.fileIndex);
      if (!bytes || bytes.length !== item.size) return null;
      reps.push({ mime: item.mime, bytes });
    }
  }
  return computeContentHash(reps) === payload.contentHash ? reps : null;
}
