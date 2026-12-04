/**
 * Выбор ядра. Падать из-за отсутствия нативного модуля приложение не должно
 * никогда: в Expo Go и на iOS его в бинарнике нет, и `requireOptionalNativeModule`
 * вернёт `null`, а не бросит исключение.
 */

import type { ClientOptions } from '@ecosystem/client';

import { EcoCore } from '../../modules/eco-core';
import { TsBackend } from './ts-backend';
import type { EcoBackend } from './types';

/**
 * Слинкован ли нативный модуль. В Expo Go — нет, в dev-сборке Android — да.
 * Пока это только индикатор: ядро на Rust подключится следующим шагом.
 */
export const nativeModuleLinked = EcoCore !== null;

export async function createBackend(options: ClientOptions): Promise<EcoBackend> {
  return TsBackend.create(options);
}

export * from './types';
export { TsBackend };
