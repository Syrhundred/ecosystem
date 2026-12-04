import { formatBytes, formatCode, LANGUAGES, PLATFORM_LABEL } from '@ecosystem/i18n';
import { useEffect, useState } from 'react';

import { api, type Offer, type Pairing, type Snapshot } from '../api';
import { useI18n } from '../i18n';
import { CloseIcon, FolderIcon, LockIcon, PlatformIcon } from '../icons';
import type { Run } from './Devices';

function Modal({ children, onClose, label }: { children: React.ReactNode; onClose?: () => void; label: string }) {
  useEffect(() => {
    if (!onClose) return;
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && onClose();
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose]);
  return (
    <div className="overlay" role="dialog" aria-modal="true" aria-label={label}>
      <div className="modal">{children}</div>
    </div>
  );
}

export function PairingDialog({ pairing, run }: { pairing: Pairing; run: Run }) {
  const { t } = useI18n();
  const name = pairing.deviceName ?? pairing.address;
  return (
    <Modal label={t.pairing}>
      <div className="modal__icon">
        <LockIcon size={22} />
      </div>
      <h2 className="modal__title">{t.pairingWith(name)}</h2>
      <p className="modal__text">
        {pairing.inbound ? t.pairingInbound : t.pairingOutbound} {t.pairingCheck}
      </p>
      <div className="code" aria-label={t.codeLabel(pairing.code)}>
        {formatCode(pairing.code)}
      </div>
      <p className="modal__fineprint">
        {pairing.platform && <>{PLATFORM_LABEL[pairing.platform]} · </>}
        {pairing.address}. {t.pairingWarning}
      </p>
      {/* Кнопки без фокуса по умолчанию: случайный Enter не должен спаривать. */}
      <div className="modal__actions">
        <button className="btn" onClick={() => run(api.respondPairing(pairing.id, false))}>
          {t.codesDiffer}
        </button>
        <button className="btn btn--primary" onClick={() => run(api.respondPairing(pairing.id, true))}>
          {t.codesMatch}
        </button>
      </div>
    </Modal>
  );
}

export function OfferDialog({ offer, downloadDir, run }: { offer: Offer; downloadDir: string; run: Run }) {
  const { lang, t } = useI18n();
  const shown = offer.files.slice(0, 5);
  return (
    <Modal label={t.incomingFiles}>
      <h2 className="modal__title">{t.sends(offer.fromName, offer.files.length)}</h2>
      <p className="modal__text">{formatBytes(lang, offer.totalSize)}</p>
      <ul className="file-list">
        {shown.map((f, i) => (
          <li key={i}>
            <span className="file-list__name">{f.name}</span>
            <span className="file-list__size">{formatBytes(lang, f.size)}</span>
          </li>
        ))}
        {offer.files.length > shown.length && <li className="muted">{t.moreFiles(offer.files.length - shown.length)}</li>}
      </ul>
      <p className="modal__fineprint">
        <FolderIcon size={13} /> {t.saveTo(downloadDir)}
      </p>
      <div className="modal__actions">
        <button className="btn" onClick={() => run(api.rejectOffer(offer.transferId))}>
          {t.decline}
        </button>
        <button className="btn btn--primary" onClick={() => run(api.acceptOffer(offer.transferId))}>
          {t.accept}
        </button>
      </div>
    </Modal>
  );
}

export function SettingsDialog({ snapshot, onClose, onShortcuts, run }: {
  snapshot: Snapshot;
  onClose: () => void;
  onShortcuts: () => void;
  run: Run;
}) {
  const { t } = useI18n();
  const [name, setName] = useState(snapshot.device.name);
  const fp = snapshot.device.fingerprint.match(/.{1,4}/g)?.join(' ') ?? '';
  return (
    <Modal label={t.settings} onClose={onClose}>
      <div className="modal__header">
        <h2 className="modal__title">{t.settings}</h2>
        <button className="icon-btn" aria-label={t.close} onClick={onClose}>
          <CloseIcon />
        </button>
      </div>

      <label className="field">
        <span className="field__label">{t.deviceName}</span>
        <form
          className="field__row"
          onSubmit={(e) => {
            e.preventDefault();
            run(api.setDeviceName(name));
          }}
        >
          <input className="input" value={name} maxLength={63} onChange={(e) => setName(e.target.value)} />
          <button className="btn btn--sm" type="submit" disabled={!name.trim()}>
            {t.save}
          </button>
        </form>
        {snapshot.restartRequired && <span className="field__hint">{t.restartForName}</span>}
      </label>

      <label className="field">
        <span className="field__label">{t.language}</span>
        <select
          className="input"
          value={snapshot.languageSetting}
          onChange={(e) => run(api.setLanguage(e.target.value))}
        >
          {LANGUAGES.map((l) => (
            <option key={l.value} value={l.value}>
              {l.label}
            </option>
          ))}
        </select>
      </label>

      <div className="field">
        <span className="field__label">{t.incomingFolder}</span>
        <div className="field__row">
          <code className="path" title={snapshot.downloadDir}>{snapshot.downloadDir}</code>
          <button className="btn btn--sm" onClick={() => run(api.chooseDownloadDir())}>{t.change}</button>
          <button className="btn btn--sm btn--ghost" onClick={() => run(api.openDownloadDir())}>{t.open}</button>
        </div>
      </div>

      <div className="field">
        <span className="field__label">{t.shortcutsSection}</span>
        <div className="field__row">
          <span className="muted field__grow">{snapshot.shortcuts.enabled ? t.shortcutsOn : t.shortcutsOff}</span>
          <button className="btn btn--sm" onClick={onShortcuts}>{t.configure}</button>
        </div>
      </div>

      <div className="field">
        <span className="field__label">{t.thisDevice}</span>
        <dl className="facts">
          <dt>{t.platform}</dt>
          <dd>
            <PlatformIcon platform={snapshot.device.platform} size={14} /> {PLATFORM_LABEL[snapshot.device.platform]}
          </dd>
          <dt>{t.address}</dt>
          <dd><code>{snapshot.device.listenAddr}</code></dd>
          <dt>{t.fingerprint}</dt>
          <dd><code>{fp}</code></dd>
        </dl>
      </div>
    </Modal>
  );
}
