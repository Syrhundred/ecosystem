import { formatAgo } from '@ecosystem/i18n';

import type { Activity } from '../api';
import { useI18n } from '../i18n';
import { ArrowDownIcon, ArrowUpIcon, WarnIcon } from '../icons';

export function ClipboardFeed({ activity, enabled, available, now }: {
  activity: Activity[];
  enabled: boolean;
  available: boolean;
  now: number;
}) {
  const { lang, t } = useI18n();
  return (
    <section className="panel">
      <header className="panel__header">
        <h2>{t.clipboard}</h2>
        {!available ? (
          <span className="badge badge--warn">{t.unavailable}</span>
        ) : !enabled ? (
          <span className="badge">{t.paused}</span>
        ) : null}
      </header>
      {activity.length === 0 ? (
        <p className="muted">{available ? t.clipboardEmpty : t.clipboardUnavailable}</p>
      ) : (
        <ul className="feed">
          {activity.map((a) => (
            <li key={a.id} className={`feed__item feed__item--${a.kind}`}>
              <span className="feed__icon">
                {a.kind === 'sent' ? <ArrowUpIcon size={14} /> : a.kind === 'received' ? <ArrowDownIcon size={14} /> : <WarnIcon size={14} />}
              </span>
              <span className="feed__text">
                {a.peerName && <strong>{a.peerName}: </strong>}
                {a.summary}
              </span>
              <time className="feed__time">{formatAgo(lang, a.at, now)}</time>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
