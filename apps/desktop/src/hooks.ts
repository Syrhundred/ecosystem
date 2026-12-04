import { useEffect, useState } from 'react';

import { api, backend, type Snapshot, type Toast } from './api';

/** Снимок состояния бэкенда: начальный запрос + подписка на обновления. */
export function useSnapshot(): Snapshot | null {
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    (async () => {
      const b = await backend();
      unlisten = await b.onState((s) => !cancelled && setSnapshot(s));
      const initial = await api.getSnapshot();
      if (!cancelled) setSnapshot((prev) => prev ?? initial);
    })();
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);
  return snapshot;
}

export interface ToastItem extends Toast {
  id: number;
}

/** Всплывающие сообщения: бэкенд (`eco://toast`) + локальные ошибки команд. */
export function useToasts(): [ToastItem[], (t: Toast) => void, (id: number) => void] {
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const dismiss = (id: number) => setToasts((all) => all.filter((t) => t.id !== id));
  const push = (t: Toast) => {
    const id = Date.now() + Math.random();
    setToasts((all) => [...all.slice(-3), { ...t, id }]);
    setTimeout(() => dismiss(id), t.kind === 'error' ? 7000 : 4000);
  };
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    backend().then((b) => b.onToast(push)).then((u) => (unlisten = u));
    return () => unlisten?.();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  return [toasts, push, dismiss];
}

/** Текущее время с шагом в секунду — для «2 мин назад» и скорости. */
export function useNow(intervalMs = 1000): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), intervalMs);
    return () => clearInterval(t);
  }, [intervalMs]);
  return now;
}
