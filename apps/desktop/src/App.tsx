import { PLATFORM_LABEL, resolveLang } from '@ecosystem/i18n';
import { useCallback, useEffect, useRef, useState } from 'react';

import { api, backend } from './api';
import { ClipboardFeed } from './components/ClipboardFeed';
import { Devices, type Run } from './components/Devices';
import { OfferDialog, PairingDialog, SettingsDialog } from './components/Dialogs';
import { PhoneDialog } from './components/PhoneDialog';
import { ShortcutsDialog } from './components/ShortcutsDialog';
import { Transfers } from './components/Transfers';
import { useNow, useSnapshot, useToasts } from './hooks';
import { I18nProvider, useI18n } from './i18n';
import { AppLogo, CloseIcon, GearIcon } from './icons';

/** Устройство под курсором (карточка с `data-device-id`). */
function deviceAt(x: number, y: number): string | null {
  const el = document.elementFromPoint(x, y)?.closest<HTMLElement>('[data-device-id]');
  return el?.dataset.deviceId ?? null;
}

export function App() {
  const snapshot = useSnapshot();
  // До первого снапшота (заставка) язык берём из системы.
  const lang = snapshot?.language ?? resolveLang('auto', navigator.language);
  return (
    <I18nProvider lang={lang}>
      <Main snapshot={snapshot} />
    </I18nProvider>
  );
}

function Main({ snapshot }: { snapshot: ReturnType<typeof useSnapshot> }) {
  const { t } = useI18n();
  const [toasts, pushToast, dismissToast] = useToasts();
  const mockMode = new URLSearchParams(location.search).get('mock');
  const [settingsOpen, setSettingsOpen] = useState(() => mockMode === 'settings');
  const [phoneOpen, setPhoneOpen] = useState(() => mockMode === 'phone');
  const [shortcutsOpen, setShortcutsOpen] = useState(() => mockMode === 'shortcuts');
  const [dropTarget, setDropTarget] = useState<string | null>(null);
  const now = useNow();

  const run: Run = useCallback(
    (action) => {
      action.catch((e: unknown) => pushToast({ kind: 'error', message: String(e) }));
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [],
  );

  // Drag & drop файлов из файлового менеджера на карточку устройства.
  const runRef = useRef(run);
  runRef.current = run;
  const dropHintRef = useRef(t.dropOnDevice);
  dropHintRef.current = t.dropOnDevice;
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    backend()
      .then((b) =>
        b.onFileDrop((e) => {
          if (e.type === 'leave') return setDropTarget(null);
          const target = deviceAt(e.x, e.y);
          if (e.type === 'over') return setDropTarget(target);
          setDropTarget(null);
          if (target) runRef.current(api.sendFiles(target, e.paths));
          else pushToast({ kind: 'info', message: dropHintRef.current });
        }),
      )
      .then((u) => (unlisten = u));
    return () => unlisten?.();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  if (!snapshot) {
    return (
      <div className="splash">
        <AppLogo size={48} />
        <span className="spinner" />
      </div>
    );
  }

  const connected = snapshot.devices.filter((d) => d.status === 'connected').length;
  const pairing = snapshot.pairings[0];
  const offer = snapshot.offers[0];

  return (
    <div className="app">
      <header className="topbar">
        <div className="brand">
          <AppLogo />
          <div>
            <h1>Ecosystem</h1>
            <p className="brand__sub">
              {snapshot.device.name} · {PLATFORM_LABEL[snapshot.device.platform]} ·{' '}
              {connected > 0 ? t.connectedCount(connected) : t.noConnections}
            </p>
          </div>
        </div>
        <div className="topbar__actions">
          <label className={`switch${snapshot.clipboardAvailable ? '' : ' switch--disabled'}`} title={t.clipboardSync}>
            <input
              type="checkbox"
              checked={snapshot.clipboardEnabled && snapshot.clipboardAvailable}
              disabled={!snapshot.clipboardAvailable}
              onChange={(e) => run(api.setClipboardEnabled(e.target.checked))}
            />
            <span className="switch__track" />
            <span className="switch__label">{t.clipboard}</span>
          </label>
          <button className="icon-btn" aria-label={t.settings} onClick={() => setSettingsOpen(true)}>
            <GearIcon />
          </button>
        </div>
      </header>

      <main className="layout">
        <Devices devices={snapshot.devices} dropTarget={dropTarget} run={run} onPhone={() => setPhoneOpen(true)} />
        <div className="side">
          <Transfers transfers={snapshot.transfers} now={now} run={run} />
          <ClipboardFeed
            activity={snapshot.activity}
            enabled={snapshot.clipboardEnabled}
            available={snapshot.clipboardAvailable}
            now={now}
          />
        </div>
      </main>

      {/* Спаривание важнее всего: пока открыт код, остальные диалоги ждут. */}
      {pairing ? (
        <PairingDialog key={pairing.id} pairing={pairing} run={run} />
      ) : offer ? (
        <OfferDialog key={offer.transferId} offer={offer} downloadDir={snapshot.downloadDir} run={run} />
      ) : shortcutsOpen ? (
        <ShortcutsDialog
          shortcuts={snapshot.shortcuts}
          clipboardAvailable={snapshot.clipboardAvailable}
          onClose={() => setShortcutsOpen(false)}
          run={run}
        />
      ) : settingsOpen ? (
        <SettingsDialog
          snapshot={snapshot}
          onClose={() => setSettingsOpen(false)}
          onShortcuts={() => {
            setSettingsOpen(false);
            setShortcutsOpen(true);
          }}
          run={run}
        />
      ) : phoneOpen ? (
        <PhoneDialog
          device={snapshot.device}
          onClose={() => setPhoneOpen(false)}
          onShortcuts={() => {
            setPhoneOpen(false);
            setShortcutsOpen(true);
          }}
        />
      ) : null}

      <div className="toasts" aria-live="polite">
        {toasts.map((toast) => (
          <div key={toast.id} className={`toast toast--${toast.kind}`}>
            <span>{toast.message}</span>
            <button className="icon-btn icon-btn--sm" aria-label={t.close} onClick={() => dismissToast(toast.id)}>
              <CloseIcon size={12} />
            </button>
          </div>
        ))}
      </div>
    </div>
  );
}
