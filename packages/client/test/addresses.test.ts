import { describe, expect, it } from 'vitest';

import { connectionCandidates, mdnsHost } from '../src/addresses';

const ID = '1d1e0d6a-6b3d-4f36-9a4f-2f3a0f4f7c11';

describe('connectionCandidates', () => {
  it('ставит имя mDNS после известных адресов', () => {
    expect(connectionCandidates(['192.168.1.15:47001'], ID)).toEqual([
      '192.168.1.15:47001',
      `${mdnsHost(ID)}:47001`,
    ]);
  });

  it('добавляет имя для каждого виденного порта', () => {
    expect(connectionCandidates(['192.168.1.15:47001', '10.8.0.2:47002'], ID)).toEqual([
      '192.168.1.15:47001',
      '10.8.0.2:47002',
      `${mdnsHost(ID)}:47001`,
      `${mdnsHost(ID)}:47002`,
    ]);
  });

  // Сохранённое имя не должно опережать числовой адрес: резолв медленнее.
  it('числовые адреса идут раньше имён из хранилища', () => {
    expect(connectionCandidates([`${mdnsHost(ID)}:47001`, '192.168.1.15:47001'], ID)).toEqual([
      '192.168.1.15:47001',
      `${mdnsHost(ID)}:47001`,
    ]);
  });

  it('не дублирует уже известное имя', () => {
    const out = connectionCandidates([`${mdnsHost(ID)}:47001`], ID);
    expect(out).toEqual([`${mdnsHost(ID)}:47001`]);
  });

  it('IPv6 в скобках считается числовым адресом', () => {
    expect(connectionCandidates(['[fd00::1]:47001'], ID)).toEqual([
      '[fd00::1]:47001',
      `${mdnsHost(ID)}:47001`,
    ]);
  });

  // Ручной ввод адреса: устройство ещё неизвестно, строить имя не из чего.
  it('без deviceId возвращает только переданные адреса', () => {
    expect(connectionCandidates(['192.168.1.15:47001'], null)).toEqual(['192.168.1.15:47001']);
  });

  it('чистит пустые значения и дубликаты', () => {
    expect(connectionCandidates([' 192.168.1.15:47001 ', '', '192.168.1.15:47001'], null)).toEqual([
      '192.168.1.15:47001',
    ]);
  });

  it('адрес без порта не порождает кандидата', () => {
    expect(connectionCandidates(['workstation'], ID)).toEqual(['workstation']);
  });
});
