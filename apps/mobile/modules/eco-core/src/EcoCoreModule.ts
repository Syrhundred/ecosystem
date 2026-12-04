import { NativeModule, requireOptionalNativeModule } from 'expo';

import type { EcoCoreEvents } from './EcoCore.types';

declare class EcoCoreModule extends NativeModule<EcoCoreEvents> {
  /** Версия нативного модуля — ею проверяется, что автолинковка сработала. */
  readonly version: string;
  isRunning(): boolean;
}

// В Expo Go и на iOS модуля в бинарнике нет. `requireOptionalNativeModule`
// вернёт null вместо исключения — приложение останется рабочим и просто
// уйдёт на TS-клиент.
export default requireOptionalNativeModule<EcoCoreModule>('EcoCore');
