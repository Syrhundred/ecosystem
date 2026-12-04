/** Асинхронная очередь-«почтовый ящик» для задач передач. */
export class AsyncQueue<T> {
  private items: T[] = [];
  private waiters: ((v: T | typeof TIMEOUT) => void)[] = [];

  push(item: T): void {
    const w = this.waiters.shift();
    if (w) w(item);
    else this.items.push(item);
  }

  /** Следующий элемент или `TIMEOUT`. */
  next(timeoutMs: number): Promise<T | typeof TIMEOUT> {
    const item = this.items.shift();
    if (item !== undefined) return Promise.resolve(item);
    return new Promise((resolve) => {
      const waiter = (v: T | typeof TIMEOUT) => {
        clearTimeout(timer);
        resolve(v);
      };
      const timer = setTimeout(() => {
        const i = this.waiters.indexOf(waiter);
        if (i >= 0) this.waiters.splice(i, 1);
        resolve(TIMEOUT);
      }, timeoutMs);
      this.waiters.push(waiter);
    });
  }

  /** Всё, что уже пришло, без ожидания. */
  drain(): T[] {
    return this.items.splice(0);
  }
}

export const TIMEOUT = Symbol('timeout');

export const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
