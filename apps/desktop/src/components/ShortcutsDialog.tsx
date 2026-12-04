import { useState } from 'react';

import { api, type Shortcuts } from '../api';
import { useI18n } from '../i18n';
import { CloseIcon, WarnIcon } from '../icons';
import type { Run } from './Devices';
import { QrCode } from './Qr';

/**
 * Настройка «почти бесшовной» вставки на iPhone: две команды в приложении
 * «Команды» + двойное/тройное касание задней панели.
 */
export function ShortcutsDialog({ shortcuts, clipboardAvailable, onClose, run }: {
  shortcuts: Shortcuts;
  clipboardAvailable: boolean;
  onClose: () => void;
  run: Run;
}) {
  const { t } = useI18n();
  const [urlIndex, setUrlIndex] = useState(0);
  const url = shortcuts.urls[urlIndex] ?? shortcuts.urls[0];

  return (
    <div className="overlay" role="dialog" aria-modal="true" aria-label={t.shortcutsTitle} onClick={onClose}>
      <div className="modal modal--wide modal--tall" onClick={(e) => e.stopPropagation()}>
        <div className="modal__header">
          <h2 className="modal__title">{t.shortcutsTitle}</h2>
          <button className="icon-btn" aria-label={t.close} onClick={onClose}>
            <CloseIcon />
          </button>
        </div>
        <p className="modal__text">{t.shortcutsIntro}</p>

        <label className="toggle-row">
          <span className="switch">
            <input
              type="checkbox"
              checked={shortcuts.enabled}
              disabled={!clipboardAvailable}
              onChange={(e) => run(api.setShortcutsEnabled(e.target.checked))}
            />
            <span className="switch__track" />
          </span>
          <span>{t.shortcutsToggle}</span>
        </label>

        <div className="callout">
          <WarnIcon size={16} />
          <span>{t.shortcutsWarning}</span>
        </div>

        {shortcuts.error && <p className="field__hint">{t.shortcutsFailed(shortcuts.error)}</p>}

        {shortcuts.enabled && url && (
          <>
            <div className="phone-pair shortcuts-setup">
              <div className="shortcuts-qr">
                <QrCode text={url} label={t.shortcutsQr} size={190} />
                {shortcuts.urls.length > 1 && (
                  <select className="input" value={urlIndex} onChange={(e) => setUrlIndex(Number(e.target.value))}>
                    {shortcuts.urls.map((u, i) => (
                      <option key={u} value={i}>
                        {new URL(u).host}
                      </option>
                    ))}
                  </select>
                )}
                <p className="muted">{t.shortcutsScan}</p>
              </div>
              <div className="steps-block">
                <h3>{t.shortcutsPullTitle}</h3>
                <ol className="steps">
                  {t.shortcutsPullSteps.map((step, i) => <li key={i}>{step}</li>)}
                </ol>
                <h3>{t.shortcutsPushTitle}</h3>
                <ol className="steps">
                  {t.shortcutsPushSteps.map((step, i) => <li key={i}>{step}</li>)}
                </ol>
                <h3>{t.shortcutsTapTitle}</h3>
                <ol className="steps">
                  <li>{t.shortcutsTapStep}</li>
                </ol>
              </div>
            </div>
            <p className="modal__fineprint">
              {t.shortcutsFirstRun} {t.shortcutsLeaked}{' '}
              <button
                className="link-btn"
                onClick={() => {
                  if (confirm(t.shortcutsRotateConfirm)) run(api.regenerateShortcutsToken());
                }}
              >
                {t.shortcutsRotate}
              </button>
            </p>
          </>
        )}
      </div>
    </div>
  );
}
