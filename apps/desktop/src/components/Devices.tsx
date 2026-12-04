import { PLATFORM_LABEL } from '@ecosystem/i18n';
import { useState } from 'react';

import { api, type Device } from '../api';
import { useI18n } from '../i18n';
import { PhoneIcon, PlatformIcon } from '../icons';

export type Run = (action: Promise<unknown>) => void;

function DeviceCard({ device, dropTarget, run }: { device: Device; dropTarget: boolean; run: Run }) {
  const { t } = useI18n();
  const [menuOpen, setMenuOpen] = useState(false);
  const connected = device.status === 'connected';

  return (
    <article
      className={`device device--${device.status}${dropTarget ? ' device--drop' : ''}`}
      // По этому атрибуту drag & drop определяет, на какое устройство бросили файлы.
      data-device-id={connected ? device.id : undefined}
    >
      <div className="device__icon">
        <PlatformIcon platform={device.platform} size={30} />
        <span className={`dot dot--${device.status}`} />
      </div>
      <div className="device__body">
        <h3 className="device__name" title={device.name}>{device.name}</h3>
        <p className="device__meta">
          {t.status[device.status]}
          {device.platform && <> · {PLATFORM_LABEL[device.platform] ?? device.platform}</>}
        </p>
      </div>

      <div className="device__actions">
        {device.paired && (
          <div className="menu">
            <button className="icon-btn" aria-label={t.more} onClick={() => setMenuOpen((v) => !v)}>
              ⋯
            </button>
            {menuOpen && (
              <div className="menu__popup" onMouseLeave={() => setMenuOpen(false)}>
                <button
                  className="menu__item menu__item--danger"
                  onClick={() => {
                    setMenuOpen(false);
                    run(api.unpairDevice(device.id));
                  }}
                >
                  {t.unpair}
                </button>
              </div>
            )}
          </div>
        )}
      </div>

      {connected && (
        // Зона сброса — она же кнопка выбора файлов.
        <button className="device__drop" onClick={() => run(api.pickAndSend(device.id))}>
          {dropTarget ? t.dropRelease : t.dropHint}
        </button>
      )}
      {device.status === 'discovered' && (
        <button className="btn device__wide" disabled={device.connecting} onClick={() => run(api.pairDevice(device.id))}>
          {device.connecting ? <><span className="spinner" /> {t.waitingConfirmation}</> : t.pair}
        </button>
      )}
    </article>
  );
}

function ConnectByAddress({ run }: { run: Run }) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const [address, setAddress] = useState('');
  if (!open) {
    return (
      <button className="link-btn" onClick={() => setOpen(true)}>
        {t.connectByAddress}
      </button>
    );
  }
  return (
    <form
      className="address-form"
      onSubmit={(e) => {
        e.preventDefault();
        if (!address.trim()) return;
        run(api.connectAddress(address));
        setAddress('');
        setOpen(false);
      }}
    >
      <input
        autoFocus
        className="input"
        placeholder="192.168.1.20:47001"
        value={address}
        onChange={(e) => setAddress(e.target.value)}
        onKeyDown={(e) => e.key === 'Escape' && setOpen(false)}
      />
      <button className="btn btn--sm" type="submit">{t.connect}</button>
    </form>
  );
}

export function Devices({ devices, dropTarget, run, onPhone }: {
  devices: Device[];
  dropTarget: string | null;
  run: Run;
  onPhone: () => void;
}) {
  const { t } = useI18n();
  return (
    <section className="panel panel--devices">
      <header className="panel__header">
        <h2>{t.devices}</h2>
        <div className="panel__tools">
          <ConnectByAddress run={run} />
          <button className="btn btn--sm" onClick={onPhone}>
            <PhoneIcon size={15} /> {t.connectPhone}
          </button>
        </div>
      </header>
      {devices.length === 0 ? (
        <div className="empty">
          <div className="empty__radar" />
          <p className="empty__title">{t.searchingTitle}</p>
          <p className="empty__text">{t.searchingText}</p>
        </div>
      ) : (
        <div className="devices">
          {devices.map((d) => (
            <DeviceCard key={d.id} device={d} dropTarget={dropTarget === d.id} run={run} />
          ))}
        </div>
      )}
    </section>
  );
}
