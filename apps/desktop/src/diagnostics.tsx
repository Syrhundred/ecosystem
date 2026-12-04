/**
 * Диагностика интерфейса: ошибка в React не должна оставлять пустое окно.
 * ErrorBoundary показывает текст ошибки, а глобальные обработчики пересылают
 * ошибки JavaScript в лог Rust (видно в терминале `tauri dev`).
 */

import { Component, type ErrorInfo, type ReactNode } from 'react';

import { inTauri } from './api';
import { dictionaryFor, getActiveLang } from './i18n';

export function reportError(where: string, error: unknown): void {
  const message = error instanceof Error ? `${error.name}: ${error.message}\n${error.stack ?? ''}` : String(error);
  console.error(`[${where}]`, error);
  if (inTauri) {
    import('@tauri-apps/api/core')
      .then(({ invoke }) => invoke('log_frontend_error', { location: where, message }))
      .catch(() => {});
  }
}

export function installGlobalErrorHandlers(): void {
  window.addEventListener('error', (e) => reportError('window.onerror', e.error ?? e.message));
  window.addEventListener('unhandledrejection', (e) => reportError('unhandledrejection', e.reason));
}

export class ErrorBoundary extends Component<{ children: ReactNode }, { error: Error | null }> {
  override state: { error: Error | null } = { error: null };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  override componentDidCatch(error: Error, info: ErrorInfo) {
    reportError('react', new Error(`${error.message}\n${info.componentStack ?? ''}`));
  }

  override render() {
    if (!this.state.error) return this.props.children;
    // Граница живёт вне I18nProvider — берём последний активный язык.
    const t = dictionaryFor(getActiveLang());
    return (
      <div className="crash">
        <h1>{t.crashTitle}</h1>
        <p>{t.crashText}</p>
        <pre>{`${this.state.error.message}\n${this.state.error.stack ?? ''}`}</pre>
        <button className="btn btn--primary" onClick={() => location.reload()}>
          {t.reload}
        </button>
      </div>
    );
  }
}
