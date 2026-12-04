import { formatBytes, localizeTransferError } from '@ecosystem/i18n';

import { api, type Transfer } from '../api';
import { useI18n, type Dict } from '../i18n';
import { ArrowDownIcon, ArrowUpIcon, FolderIcon } from '../icons';
import type { Run } from './Devices';

function speed(t: Transfer, now: number, dict: Dict): string | null {
  const end = t.finishedAt ?? now;
  const seconds = (end - t.startedAt) / 1000;
  const bytes = t.done - t.resumed;
  if (seconds < 0.5 || bytes <= 0) return null;
  return dict.perSecond(bytes / seconds);
}

function TransferRow({ transfer: x, now, run }: { transfer: Transfer; now: number; run: Run }) {
  const { lang, t } = useI18n();
  const pct = x.total === 0 ? 100 : Math.round((x.done / x.total) * 100);
  const title = x.files.length === 1 ? x.files[0] : t.andMore(x.files[0] ?? '', x.files.length - 1);
  const toFrom = x.direction === 'send' ? `→ ${x.peerName}` : `← ${x.peerName}`;
  const active = x.state === 'active' || x.state === 'waiting';
  const rate = speed(x, now, t);

  let status: string;
  switch (x.state) {
    case 'waiting':
      status = t.waitingAccept;
      break;
    case 'active':
      status = `${t.progress(x.done, x.total)}${rate ? ` · ${rate}` : ''}`;
      break;
    case 'done':
      status = `${formatBytes(lang, x.total)}${rate ? ` · ${rate}` : ''}`;
      break;
    case 'failed':
      status = x.error ? localizeTransferError(lang, x.error) : t.failed;
  }

  return (
    <li className={`transfer transfer--${x.state}`}>
      <span className={`transfer__dir transfer__dir--${x.direction}`}>
        {x.direction === 'send' ? <ArrowUpIcon /> : <ArrowDownIcon />}
      </span>
      <div className="transfer__body">
        <div className="transfer__title" title={x.files.join('\n')}>{title}</div>
        {active && (
          <div className="progress" aria-valuenow={pct} role="progressbar">
            <div className={`progress__bar${x.state === 'waiting' ? ' progress__bar--indeterminate' : ''}`} style={{ width: `${pct}%` }} />
          </div>
        )}
        <div className="transfer__status">
          <span className="transfer__peer">{toFrom}</span> · {status}
        </div>
      </div>
      <div className="transfer__actions">
        {active && (
          <button className="btn btn--ghost btn--sm" onClick={() => run(api.cancelTransfer(x.id))}>
            {t.cancel}
          </button>
        )}
        {x.state === 'done' && x.saved[0] && (
          <button className="icon-btn" title={t.showInFolder} onClick={() => run(api.revealFile(x.saved[0]!))}>
            <FolderIcon />
          </button>
        )}
      </div>
    </li>
  );
}

export function Transfers({ transfers, now, run }: { transfers: Transfer[]; now: number; run: Run }) {
  const { t } = useI18n();
  const hasFinished = transfers.some((x) => x.state === 'done' || x.state === 'failed');
  return (
    <section className="panel">
      <header className="panel__header">
        <h2>{t.transfers}</h2>
        {hasFinished && (
          <button className="link-btn" onClick={() => run(api.clearFinished())}>
            {t.clear}
          </button>
        )}
      </header>
      {transfers.length === 0 ? (
        <p className="muted">{t.noTransfers}</p>
      ) : (
        <ul className="transfers">
          {transfers.map((x) => (
            <TransferRow key={x.id} transfer={x} now={now} run={run} />
          ))}
        </ul>
      )}
    </section>
  );
}
