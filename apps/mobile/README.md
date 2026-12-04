# apps/mobile — Ecosystem для iPhone и Android

Expo (SDK 57) + React Native. Вся сетевая логика — в `packages/client`
(TypeScript): Noise XX, спаривание, буфер обмена, передача файлов. Её
совместимость с Rust-ядром десктопа проверяется тестом
`packages/client/test/interop.test.ts`: TS-клиент против настоящего `eco-node`.

## Запуск на iPhone через Expo Go

1. Установите **Expo Go** из App Store.
2. На компьютере (iPhone и компьютер — в одной Wi-Fi-сети):

   ```bash
   cd ~/WebstormProjects/ecosystem
   pnpm install
   pnpm --filter @ecosystem/mobile start
   ```

3. Отсканируйте QR-код из терминала **камерой iPhone** — откроется Expo Go с приложением.
4. Запустите десктоп-приложение, нажмите **«Подключить телефон»** и в
   приложении на iPhone — **«Сканировать QR»**. Больше ничего подтверждать не
   нужно: QR несёт отпечаток ключа компьютера и одноразовый токен, поэтому
   устройства спариваются сами (см. `docs/protocol.md` §3.3). При вводе адреса
   вручную токена нет — там по-прежнему сверяется 6-значный код.

Если телефон не видит компьютер (другая сеть, файрвол, гостевой Wi-Fi):

* `pnpm --filter @ecosystem/mobile start -- --tunnel` — Metro через туннель Expo;
* файрвол компьютера должен пропускать TCP 8081 (Metro) и TCP 47001 (Ecosystem).

## Что умеет

* **Подключение** к компьютеру по QR-коду (или адресу вручную). QR несёт
  отпечаток ключа компьютера: если по адресу отвечает другое устройство,
  подключение отклоняется ещё до спаривания. Спаренные компьютеры
  переподключаются сами при открытии приложения и каждые 15 с, пока оно на
  экране; можно потянуть экран вниз. Кроме запомненных адресов телефон
  пробует имя `<DeviceId>.local`, которое компьютер анонсирует в mDNS, —
  оно переживает смену IP (`packages/client/src/addresses.ts`).
* **Буфер обмена.** Скопированное на компьютере приходит на телефон и
  сразу попадает в его буфер (переключатель «Автокопирование»). Кнопка
  «Буфер» отправляет текст или картинку с телефона. Крупные картинки идут
  через FILE_TRANSFER.
* **Файлы и фото.** Отправка из галереи или «Файлов»; входящие файлы после
  подтверждения сохраняются в документы приложения. Нажатие на полученный
  файл открывает меню «Поделиться» («Сохранить в Файлы», «Сохранить
  изображение», AirDrop…).
* **Лента буфера** — нажатие копирует запись снова.

## Ограничения Expo Go и iOS

| Ограничение | Почему | Как будет в нативной сборке |
|---|---|---|
| Подключение по QR/адресу, без автопоиска | в Expo Go нет mDNS (нужен нативный модуль) | Bonjour (`NWBrowser`) / Android NSD |
| Работает, пока приложение открыто | iOS замораживает приложения в фоне | то же для iOS; на Android — foreground service |
| Кнопка «Буфер» вместо автоотправки | iOS не даёт читать буфер без действия пользователя (и показывает баннер «вставлено из…») | Share Extension / Shortcuts |
| Телефон всегда инициатор | Expo Go не может слушать порт | нативный TCP-сервер |

## Устройство

```
App.tsx
└─ ClientProvider (src/client-context.tsx)   EcoClient + переподключение по AppState
   └─ HomeScreen (src/screens/HomeScreen.tsx) снимок состояния через useSyncExternalStore
      ├─ ScannerModal   — expo-camera, разбор eco://pair (parsePairingLink)
      ├─ PairingSheet / OfferSheet / AddressSheet
      └─ плитки: Буфер (expo-clipboard) · Фото (expo-image-picker) · Файлы (expo-document-picker)

src/platform.ts — адаптеры EcoClient: AsyncStorage + Keychain (expo-secure-store),
                  expo-file-system (потоковое чтение/запись через FileHandle), WebSocket
src/polyfills.ts — crypto.getRandomValues из expo-crypto (нужен @noble)
```

* **Ключ устройства** хранится в Keychain (`expo-secure-store`), список
  спаренных компьютеров — в AsyncStorage.
* **Файлы читаются и пишутся потоково** (`FileHandle.readBytes`/`writeBytes`),
  поэтому большие видео не загружаются в память целиком. SHA-256 считается
  на лету.
* **Все модули — из Expo Go**, дополнительных нативных зависимостей нет.

## Проверка без телефона

```bash
pnpm --filter @ecosystem/mobile typecheck
cd apps/mobile && npx expo export --platform ios --output-dir /tmp/eco-export   # сборка бандла Metro
npx expo-doctor
```

## Дальше: Android и нативные сборки

Тот же код работает в Expo Go на Android. Для автопоиска (mDNS), работы в
фоне и входящих соединений понадобится development build (`npx expo run:android`
или EAS Build) с нативными модулями. JS-часть и `packages/client` при этом не
меняются.
