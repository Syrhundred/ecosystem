import * as Device from 'expo-device';
import { createContext, useContext, useEffect, useState, useSyncExternalStore, type ReactNode } from 'react';
import { AppState, Platform } from 'react-native';

import { createBackend, type ClientState, type EcoBackend } from './backend';

const ClientContext = createContext<EcoBackend | null>(null);

/** Интервал фонового переподключения, пока приложение на экране. */
const RECONNECT_EVERY_MS = 15_000;

export function ClientProvider({ children, fallback }: { children: ReactNode; fallback: ReactNode }) {
  const [client, setClient] = useState<EcoBackend | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    createBackend({
      // iOS 16+ отдаёт общее «iPhone» вместо личного имени — дополняем моделью.
      deviceName: Device.deviceName && Device.deviceName !== Device.modelName ? Device.deviceName : (Device.modelName ?? 'Phone'),
      platform: Platform.OS === 'ios' ? 'ios' : 'android',
      model: [Device.modelName, Device.osName, Device.osVersion].filter(Boolean).join(' '),
      appVersion: '0.1.0',
    })
      .then(setClient)
      .catch((e: unknown) => setError(String(e)));
  }, []);

  // iOS усыпляет приложение в фоне и соединения рвутся — при возврате
  // (и периодически, пока приложение открыто) переподключаемся к компьютерам.
  useEffect(() => {
    if (!client || !client.capabilities.needsPolling) return;
    client.reconnectAll();
    const timer = setInterval(() => AppState.currentState === 'active' && client.reconnectAll(), RECONNECT_EVERY_MS);
    const sub = AppState.addEventListener('change', (s) => s === 'active' && client.reconnectAll());
    return () => {
      clearInterval(timer);
      sub.remove();
    };
  }, [client]);

  if (error) throw new Error(error);
  if (!client) return <>{fallback}</>;
  return <ClientContext.Provider value={client}>{children}</ClientContext.Provider>;
}

export function useClient(): EcoBackend {
  const client = useContext(ClientContext);
  if (!client) throw new Error('useClient outside ClientProvider');
  return client;
}

export function useClientState(): ClientState {
  const client = useClient();
  return useSyncExternalStore(client.subscribe, client.getState);
}
