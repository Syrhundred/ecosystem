import react from '@vitejs/plugin-react';
import { defineConfig } from 'vite';

// Настройки из шаблона Tauri: фиксированный порт (его ждёт tauri.conf.json),
// без очистки экрана (чтобы видеть ошибки Rust) и без слежки за src-tauri.
const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
  plugins: [react()],
  // В монорепо React нужен и десктопу, и мобильному приложению (версию
  // диктует Expo SDK). Две копии React = «Invalid hook call» и пустое окно,
  // поэтому всегда берём одну.
  resolve: { dedupe: ['react', 'react-dom'] },
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    ...(host && { hmr: { protocol: 'ws', host, port: 1421 } }),
    watch: { ignored: ['**/src-tauri/**'] },
  },
  envPrefix: ['VITE_', 'TAURI_ENV_'],
  build: {
    // WebView2 (Windows) — Chromium, WebKitGTK/WKWebView — Safari 13+.
    target: process.env.TAURI_ENV_PLATFORM === 'windows' ? 'chrome105' : 'safari13',
    minify: !process.env.TAURI_ENV_DEBUG,
    sourcemap: !!process.env.TAURI_ENV_DEBUG,
  },
});
