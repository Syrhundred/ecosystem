import { buildPairingLink, type DeviceId } from '@ecosystem/protocol';
import { useEffect, useState } from 'react';

import { api, type LocalDevice } from '../api';
import { useI18n } from '../i18n';
import { CloseIcon, PhoneIcon } from '../icons';
import { QrCode } from './Qr';

export function PhoneDialog({ device, onClose, onShortcuts }: { device: LocalDevice; onClose: () => void; onShortcuts: () => void }) {
  const { t } = useI18n();
  // Токен живёт ровно столько, сколько код на экране: телефон, отсканировавший
  // его, спаривается без подтверждения, и оставлять его дольше незачем.
  const [token, setToken] = useState<string | null>(null);
  useEffect(() => {
    let alive = true;
    api.issuePairingToken().then(
      (value) => alive && setToken(value),
      // Без токена QR всё ещё рабочий — спаривание просто спросит код.
      () => alive && setToken(null),
    );
    return () => {
      alive = false;
      void api.clearPairingToken();
    };
  }, []);

  const link = buildPairingLink({
    deviceId: device.id as DeviceId,
    fingerprint: device.fingerprint,
    name: device.name,
    addresses: device.lanAddresses,
    ...(token !== null && { token }),
  });
  return (
    <div className="overlay" role="dialog" aria-modal="true" aria-label={t.connectPhone} onClick={onClose}>
      <div className="modal modal--wide" onClick={(e) => e.stopPropagation()}>
        <div className="modal__header">
          <h2 className="modal__title">{t.connectPhone}</h2>
          <button className="icon-btn" aria-label={t.close} onClick={onClose}>
            <CloseIcon />
          </button>
        </div>
        {device.lanAddresses.length === 0 ? (
          <p className="modal__text">{t.noNetwork}</p>
        ) : (
          <div className="phone-pair">
            <QrCode text={link} label={t.qrConnect} />
            <ol className="steps">
              <li>
                <PhoneIcon size={16} /> {t.phoneStep1}
              </li>
              <li>{t.phoneStep2}</li>
              <li>{t.phoneStep3}</li>
              <li className="muted">
                {t.phoneStepManual} {device.lanAddresses.map((a) => <code key={a}>{a}</code>)}
              </li>
            </ol>
          </div>
        )}
        <p className="modal__fineprint">
          {t.phoneShortcutsHint}{' '}
          <button className="link-btn" onClick={onShortcuts}>{t.phoneShortcutsLink}</button>
        </p>
      </div>
    </div>
  );
}
